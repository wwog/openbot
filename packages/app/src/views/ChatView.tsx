// 视图层：把 Hook 产出的数据映射到纯展示组件，不含协议调用与业务状态。

import {
  Composer,
  MessageBubble,
  SidebarFrame,
  type ChatMessage,
  type NavItem,
  type NavTab,
  type RouteFrame,
} from '@openbot/ui';

export interface NavProps {
  title: string;
  items: NavItem[];
  activeId: string;
  activeTab: NavTab;
  onSelect: (id: string) => void;
  onTabChange: (tab: NavTab) => void;
}

export interface ChatViewProps {
  frame: RouteFrame;
  navProps: NavProps;
  messages: ChatMessage[];
  draft: string;
  sending: boolean;
  connected: boolean;
  error: string | null;
  onDraftChange: (value: string) => void;
  onSend: () => void;
  onCancel: () => void;
}

export function ChatView(props: ChatViewProps) {
  if (props.frame.kind === 'nav') {
    return <SidebarFrame {...props.navProps} />;
  }

  return (
    <>
      <div className="ob-messages">
        {props.messages.map((message) => (
          <MessageBubble key={message.id} message={message} />
        ))}
      </div>
      <div className="ob-composer__status" data-connected={props.connected}>
        {props.error ?? (props.connected ? '已连接' : '连接中')}
      </div>
      <Composer
        value={props.draft}
        disabled={props.sending}
        onChange={props.onDraftChange}
        onSubmit={props.onSend}
        onAttach={props.onCancel}
      />
    </>
  );
}
