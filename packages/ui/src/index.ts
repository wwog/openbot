import './styles.css';

export type { ChatMessage, NavItem, NavTab, RouteFrame } from './types';
export { AppShell } from './components/AppShell';
export { Composer } from './components/Composer';
export { ConversationHeader } from './components/ConversationHeader';
export { HierarchyList } from './components/HierarchyList';
export { MessageBubble } from './components/MessageBubble';
export { RouteStack } from './components/RouteStack';
export { SidebarFrame } from './components/SidebarFrame';

// Codroid 设计系统以命名空间导出：组件名与现有骨架重合，顶层不做合并，
// 应用层通过 `Codroid.ConversationView` 显式选择迁移后的实现。
export * as Codroid from './codroid';

// 迁移后的视图模型类型按 `Agent*` 前缀转出，避免与骨架 ChatMessage/NavItem 重名。
export type {
  ApprovalOptionView as AgentApprovalOptionView,
  ApprovalView as AgentApprovalView,
  AvatarView as AgentAvatarView,
  BotView as AgentBotView,
  MessagePartView as AgentMessagePartView,
  MessageView as AgentMessageView,
  ProjectView as AgentProjectView,
  SessionView as AgentSessionView,
  TaskView as AgentTaskView,
  ToolCallView as AgentToolCallView,
} from './codroid/model';
export type {
  RouteCapsule as AgentRouteCapsule,
  RoutePage as AgentRoutePage,
} from './codroid/components/RouteStack/RouteStack';
export type { NewBotDraft as AgentNewBotDraft } from './codroid/components/views/NewBotView';
