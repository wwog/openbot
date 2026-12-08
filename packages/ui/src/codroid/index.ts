// Agent UI 公开入口：原生 macOS 设计系统、布局组合、演示数据与外观上下文。
// Renderer 只需从这里导入，不依赖包内文件路径。

import { AppearanceSettings as AppearanceSettingsComponent } from './components/AppearanceSettings/AppearanceSettings'
import type { AppearanceSettings as AppearanceSettingsModel } from './model'
import './styles/global.css'

export type {
  ApprovalOptionView,
  ApprovalView,
  AvatarEyeStyle,
  AvatarView,
  BotCardView,
  BotInfoView,
  BotMemoryView,
  BotNoticeLevelView,
  BotPlanStepView,
  BottomNavIcon,
  BottomNavItem,
  BotView,
  BotWaitView,
  ConnectionState,
  DebugEndpoint,
  DensityOption,
  FontFamilyOption,
  LayoutSizes,
  LayoutState,
  MessageAuthor,
  MessagePartView,
  MessageRole,
  MessageStatus,
  MessageView,
  ModelApiView,
  ModelProviderView,
  NavIcon,
  NavItem,
  PaneKey,
  PresenceStatus,
  ProjectInfoView,
  ProjectRulesView,
  ProjectStatsView,
  ProjectView,
  ProviderDraftView,
  ProviderModelView,
  RiskLevel,
  SessionInfoView,
  SessionModeView,
  SessionPurposeView,
  SessionStatus,
  SessionTurnStatusView,
  SessionTurnToolView,
  SessionTurnView,
  SessionView,
  SidebarSectionId,
  TaskStatus,
  TaskView,
  ThemeMode,
  ThemeName,
  TodoItemView,
  TodoPriorityView,
  TodoStatusView,
  ToolCallView,
  ToolInfoView,
  ToolKind,
  ToolStatus,
  TraceKind,
  TraceStatus,
  TraceView,
  UsageView,
  ViewKey,
} from './model'

/** 外观设置值类型；与下方同名组件共享一个公开名称。 */
export type AppearanceSettings = AppearanceSettingsModel
/** 外观设置面板组件。 */
export const AppearanceSettings = AppearanceSettingsComponent

export type { AppearanceProviderProps } from './appearance/AppearanceProvider'
export {
  AppearanceProvider,
  defaultAppearance,
  FONT_SIZE_MAX,
  FONT_SIZE_MIN,
  resolveTheme,
  sanitizeAppearance,
  useAppearance,
} from './appearance/AppearanceProvider'
/* ---- 设置 ---- */
export type { AppearanceSettingsProps } from './components/AppearanceSettings/AppearanceSettings'
/* ---- 基础件桥（glissé 常态控件的 Codroid 调用形状） ---- */
export * from './components/base-controls'

/* ---- 布局 ---- */
export * from './components/AppShell/AppShell'
export * from './components/ArchivedChats/ArchivedChats'
export * from './components/Avatar/Avatar'
export * from './components/BotChatCard/BotChatCard'
export * from './components/BotInfoPanel/BotInfoPanel'
export * from './components/BotRow/BotRow'
export * from './components/BottomNav/BottomNav'
export * from './components/Button/Button'
export * from './components/Composer/Composer'
export * from './components/ConfirmDialog/ConfirmDialog'
export * from './components/DirectoryPicker/DirectoryPicker'
export * from './components/ContextMenu/ContextMenu'
/* ---- 会话 ---- */
export * from './components/ConversationHeader/ConversationHeader'
export * from './components/DetailPage/DetailPage'
export * from './components/EmptyState/EmptyState'
export * from './components/EmptyThread/EmptyThread'
export * from './components/FadeSwitch/FadeSwitch'
export * from './components/FreeSessionsRow/FreeSessionsRow'
export * from './components/HierarchyList/HierarchyList'
export * from './components/MessageBubble/MessageBubble'
export * from './components/MessageList/MessageList'
export * from './components/MetricStrip/MetricStrip'
export * from './components/Modal/Modal'
export * from './components/ModelDialog/ModelDialog'
export * from './components/ModelSettings/ModelSettings'
export * from './components/ProjectDialog/ProjectDialog'
export * from './components/ProjectHome/ProjectHome'
export * from './components/ProjectOverview/ProjectOverview'
export * from './components/ProjectRow/ProjectRow'
export * from './components/Ripple/RippleLayer'
export * from './components/Ripple/useRipple'
export * from './components/RouteStack/RouteStack'
export * from './components/SectionHeader/SectionHeader'
export * from './components/SessionHome/SessionHome'
export * from './components/SessionInfoPanel/SessionInfoPanel'
export * from './components/SessionRow/SessionRow'
export * from './components/SessionThread/SessionThread'
export * from './components/SessionThread/ThreadNavRail'
export * from './components/SessionThread/TodoPlan'
/* ---- 基础件（glissé 全量源码，components/base） ----
   以命名空间导出，避免与上面 Codroid 自有的 Button / Modal / Switch 等重名。 */
export * as Base from './components/base'

/* ---- 消息流（Codex 形态） ----
   Markdown 与 ApprovalCard 也在这里导出：前者是正文排版，后者是审批卡，
   两者都只有 MessageStream 一份实现。 */
export { ApprovalCard } from './components/MessageStream/ApprovalCard'
export {
  deriveStream,
  toolGroupSummary,
  toolLabel,
  Transcript,
  TurnMeta,
  formatElapsed,
  UserMessage,
  ReasoningBlock,
  ToolActivityGroup,
  CommandOutput,
  EditedFilesCard,
  DiffPreview,
  CodeBlock,
  codeLanguageLabel,
  FileLink,
  parseCodexHref,
  PlainOutputCard,
  DateDivider,
  NoticeRow,
  TurnActions,
  IosButton,
  IosSelect,
} from './components/MessageStream'
export type {
  TranscriptProps,
  MarkdownProps as StreamMarkdownProps,
  CodeBlockProps,
  ParsedFileHref,
  StreamBlock,
  StreamDiffFile,
  StreamDiffLine,
  StreamItem,
  StreamTool,
} from './components/MessageStream'
export * from './components/SidebarFrame/SidebarFrame'
export * from './components/Switch/Switch'
export * from './components/StatusDot/StatusDot'
export * from './components/StatusPill/StatusPill'
export * from './components/settings/DebugView'
export * from './components/settings/LanguageSettings'
export * from './components/settings/SegmentedControl'
export * from './components/settings/SettingsGroup'
export * from './components/settings/SettingsPage'
export * from './components/settings/SettingsRow'
export * from './components/TaskCard/TaskCard'
export * from './components/TaskList/TaskList'
export * from './components/TextField/TextField'
export * from './components/ToolCallCard/ToolCallCard'
export * from './components/ToolList/ToolList'
export * from './components/TraceList/TraceList'
export * from './components/TypingIndicator/TypingIndicator'
export * from './components/UnreadBadge/UnreadBadge'
export * from './components/UsageMeter/UsageMeter'
/* ---- 视图组合 ---- */
export * from './components/views/BotChatView'
export * from './components/views/ConversationView'
export * from './components/views/NewBotView'
export * from './components/views/NewSessionView'
export * from './components/views/SettingsView'
/* ---- 原子与列表 ---- */
export * from './icons'
export * from './utils/format'
/* ---- 国际化 ---- */
export * from './i18n'
export * from './i18n/messages'
