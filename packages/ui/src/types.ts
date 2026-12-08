// 组件层公开数据类型：纯展示数据，不含协议字段与业务状态。

export interface NavItem {
  id: string;
  label: string;
  depth: 0 | 1;
}

export type NavTab = 'chats' | 'projects' | 'settings';

export interface RouteFrame {
  id: string;
  title: string;
  kind: 'nav' | 'chat' | 'detail';
  exiting?: boolean;
}

export interface ChatMessage {
  id: string;
  role: 'user' | 'bot';
  text: string;
  time?: string;
  pending?: boolean;
}
