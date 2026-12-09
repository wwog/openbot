// 纯视图模型。组件只依赖这些类型，不感知协议层或渲染进程状态。
// Pure view models. Components depend on these types only; never on protocol or app state.

export type ViewKey = 'conversation' | 'tasks' | 'activity' | 'settings'

export type ThemeMode = 'dark' | 'light' | 'system'
export type ThemeName = 'dark' | 'light'

export type FontFamilyOption = 'system' | 'inter' | 'serif' | 'mono'
export type DensityOption = 'compact' | 'comfortable' | 'spacious'

export type PresenceStatus = 'online' | 'away' | 'busy' | 'offline'
export type ConnectionState = 'online' | 'connecting' | 'offline' | 'error'

export type NavIcon =
  | 'chat'
  | 'tasks'
  | 'activity'
  | 'settings'
  | 'search'
  | 'folder'
  | 'spark'
export type SidebarSectionId = 'bots' | 'projects' | 'free'

/** 底部三栏导航的图标集合。 */
export type BottomNavIcon = 'chat' | 'folder' | 'settings'

/** 底部导航项：机器人、项目、设置。 */
export interface BottomNavItem {
  id: string
  label: string
  icon: BottomNavIcon
  badge?: number
}

/** DebugDialog 中的本地服务端点。 */
export interface DebugEndpoint {
  http?: string
  ws?: string
  token?: string
}

export type SessionStatus = 'idle' | 'running' | 'waiting' | 'error'
export type MessageRole = 'user' | 'assistant' | 'system'
export type MessageStatus = 'sending' | 'sent' | 'streaming' | 'error'
export type ToolKind =
  | 'read'
  | 'write'
  | 'search'
  | 'shell'
  | 'network'
  | 'other'
export type ToolStatus = 'pending' | 'running' | 'success' | 'error'
export type TaskStatus = 'queued' | 'running' | 'done' | 'failed' | 'cancelled'
export type TraceStatus = 'running' | 'success' | 'error'
export type TraceKind = 'message' | 'model' | 'tool' | 'approval' | 'system'
export type RiskLevel = 'low' | 'medium' | 'high'

export type PaneKey = 'nav' | 'sidebar' | 'inspector'

/** 默认头像的眼睛样式；所有样式都是一对眼睛。 */
export type AvatarEyeStyle = 'double' | 'round' | 'squint'

/** 头像来源：图片、表情，或由形状 / 底色 / 眼睛组成的默认头像。 */
export interface AvatarView {
  imageUrl?: string
  /** 选择的 emoji；提供时代替默认的眨眼方块。 */
  emoji?: string
  /** 显式底色；省略时按 bot id 稳定派生。 */
  color?: string
  /** 非 emoji 头像的圆角形状索引（0–19）；省略时按 id 派生。 */
  shape?: number
  /** 非 emoji 头像的眼睛样式；省略时双眼。 */
  eye?: AvatarEyeStyle
}

export interface AppearanceSettings {
  theme: ThemeMode
  fontFamily: FontFamilyOption
  /** 基准字号，12–18px。 */
  fontSize: number
  density: DensityOption
}

export interface LayoutSizes {
  nav: number
  sidebar: number
  inspector: number
}

export interface LayoutState {
  sizes: LayoutSizes
  collapsed: Record<PaneKey, boolean>
}

/** 顶部机器人（群组）行所需的数据。 */
export interface BotView {
  id: string
  name: string
  /** 短角色描述；用于资料面板副标题。 */
  role?: string
  avatar?: AvatarView
  status: PresenceStatus
  statusLabel?: string
  connection?: ConnectionState
  unread?: number
  pinned?: boolean
  muted?: boolean
  preview?: string
  lastActiveAt?: number
}

export interface SessionView {
  id: string
  botId: string
  /** null 表示不属于任何项目的自由会话。 */
  projectId: string | null
  /** 派发它的父会话；`undefined` 表示根会话。 */
  parentId?: string
  /** 由哪个 bot 调度；机器人直聊的默认会话没有这个字段。 */
  dispatchedByBotId?: string
  purpose?: SessionPurposeView
  title: string
  preview?: string
  timestamp?: number
  unread?: number
  pinned?: boolean
  muted?: boolean
  status?: SessionStatus
  active?: boolean
}

export interface ProjectView {
  id: string
  botId: string
  name: string
  path?: string
  /** 项目可选开启记忆；开启后项目内会话注入 Project scope。 */
  memoryEnabled?: boolean
  unread?: number
  pinned?: boolean
  muted?: boolean
  sessions: SessionView[]
}

export interface MessageAuthor {
  id: string
  name: string
  avatar?: AvatarView
}

/** 文件级变更：消息流里的「已编辑 N 个文件」与行级 diff。 */
export interface FileChangeView {
  path: string
  kind?: 'add' | 'update' | 'delete'
  additions: number
  deletions: number
  /** 服务端给的标准 unified diff；没有时只显示统计行。 */
  diff?: string
}

export interface ToolCallView {
  id: string
  name: string
  kind: ToolKind
  status: ToolStatus
  /** 服务端算好的短标题（`Run tests`）；缺省时客户端按 name 回退。 */
  title?: string
  /** 服务端算好的一行摘要（命令 / 路径 / 查询）。 */
  subject?: string
  summary?: string
  input?: string
  output?: string
  durationMs?: number
  /**
   * 命令在 yield 时间内没有结束、仍在运行（有 session 可续读）。
   *
   * 与 `status === 'running'` 不同：那是「这一轮还没返回」，这是「已经返回了
   * 一个 session，进程还在跑」。UI 要显示「运行中」而不是「成功」。
   */
  timedOut?: boolean
  /** fileChange 类工具的文件清单；消息流用它渲染变更卡。 */
  changes?: FileChangeView[]
}

/** 协议支持的审批范围；`once` / `session` / `project` / `deny`。 */
export type ApprovalOptionView = 'once' | 'session' | 'project' | 'deny'

export interface ApprovalView {
  id: string
  /** 审批所属会话；执行页的授权必须回到这个会话，而不是当前选中的聊天。 */
  sessionId?: string
  title: string
  description?: string
  toolName?: string
  command?: string
  risk?: RiskLevel
  /** 宿主允许的放行范围；缺省时只提供一次放行与拒绝。 */
  options?: ApprovalOptionView[]
  requestedAt?: number
}

/** 会话 todo 条目的状态；与 `todo_write` 的 wire 值一致。 */
export type TodoStatusView = 'pending' | 'in_progress' | 'completed'
export type TodoPriorityView = 'high' | 'medium' | 'low'

/** 模型通过 `todo_write` 写入的一条计划。 */
export interface TodoItemView {
  content: string
  status: TodoStatusView
  priority?: TodoPriorityView
}

/**
 * 助手 turn 中按事件顺序排列的一段内容。
 *
 * 一次 turn 里模型可能交替思考、调用工具、再输出正文；旧版 `reasoning` /
 * `content` / `toolCalls` 三个字段会丢掉这个顺序，所以流式渲染以 `parts` 为准。
 * 历史消息没有 `parts` 时，组件回退到旧字段。
 */
export type MessagePartView =
  | {
      kind: 'reasoning'
      id: string
      text: string
      /** 仍在接收增量；用于决定是否自动展开与显示 shimmer。 */
      streaming?: boolean
    }
  | {
      kind: 'content'
      id: string
      text: string
      streaming?: boolean
    }
  | {
      kind: 'tool'
      id: string
      call: ToolCallView
    }
  | {
      kind: 'todo'
      id: string
      items: TodoItemView[]
      explanation?: string
    }

/** 机器人聊天里的执行卡片；与 protocol blocks 一一对应。 */
export type BotNoticeLevelView = 'info' | 'success' | 'warning' | 'error'

export interface BotPlanStepView {
  key: string
  title: string
  status: string
  sessionId?: string
  dependsOn: string[]
  summary?: string
}

export interface BotWaitView {
  mode: string
  deadline?: number
}

export type BotCardView =
  | {
      kind: 'todo'
      list: string
      items: TodoItemView[]
      explanation?: string
    }
  | {
      kind: 'plan'
      planId: string
      status: string
      steps: BotPlanStepView[]
      wait?: BotWaitView
    }
  | {
      kind: 'dispatch'
      sessionId: string
      title?: string
      status: string
      planId?: string
      step?: string
      summary?: string
    }
  | {
      kind: 'approval'
      sessionId: string
      approvalId: string
      title: string
      status: string
    }
  | {
      kind: 'bot_message'
      fromId: string
      fromName?: string
      toId: string
      toName?: string
      messageKind: string
      text: string
      outgoing: boolean
      correlationId?: string
    }
  | {
      kind: 'notice'
      level: BotNoticeLevelView
      text: string
      code?: string
    }

export interface MessageView {
  id: string
  role: MessageRole
  content: string
  /** 模型的思考过程；与最终回答分开渲染，可折叠。 */
  reasoning?: string
  timestamp: number
  /** 该消息所属的 turn；资料页用它把工具调用归到对应轨迹。 */
  turnId?: string
  author?: MessageAuthor
  status?: MessageStatus
  /** 发送 / 执行失败的详情；渲染为消息末尾的红色感叹号，悬停可见。 */
  error?: string
  toolCalls?: ToolCallView[]
  /** 按事件顺序排列的流式片段；缺省时回退到 reasoning / toolCalls / content。 */
  parts?: MessagePartView[]
  /** 机器人聊天里的执行卡片；普通会话为空。 */
  botCards?: BotCardView[]
  /** 可变卡片的合并键；文本/媒体消息为空。 */
  cardKey?: string
  /** 卡片内容的单调版本；客户端用它丢弃晚到的旧更新。 */
  revision?: number
  /** 消息引用的执行会话；卡片用它 push 到会话页。 */
  sessionId?: string
  /** turn 开始时间；与 `completedAt` 一起计算 `Worked for`。 */
  startedAt?: number
  /** turn 结束时间；流式期间为空。 */
  completedAt?: number
  approval?: ApprovalView | null
}

/** 机器人信息面板里的一条记忆索引。 */
export interface BotMemoryView {
  id: string
  category: string
  title: string
  description: string
  updatedAt?: number
}

/** 机器人信息面板的数据：配置 + 记忆索引 + 频道。 */
export interface BotInfoView {
  id: string
  name: string
  role?: string
  instructions?: string
  model: string
  /** `null` 表示不额外限制（允许全部工具）。 */
  toolAllow: string[] | null
  toolDeny: string[]
  memory: {
    enabled: boolean
    maxDocs: number
    injectBudgetTokens: number
    evolveOnRun: boolean
    docs: BotMemoryView[]
  }
  messaging: {
    enabled: boolean
    canMessage: string[] | null
    canReceive: string[] | null
    maxHops: number
    ttlSecs: number
  }
  constraints: {
    readOnly: boolean
    allowedProjects: string[] | null
    deniedProjects: string[]
    transcriptAccess: string
    scanMaxRows: number
    scanDeadlineMs: number
  }
  externalId?: string
  channels: string[]
  description?: string
}

/** 会话用途；驱动 run-only 工具。 */
export type SessionPurposeView = 'general' | 'run' | 'explore'

/** 输入框下方的执行模式：变更确认 / 自主 / 完全访问。 */
export type SessionModeView = 'confirm' | 'autonomous' | 'full_access'

/**
 * 会话信息面板的数据。
 *
 * 来自 `session.get`（归属、模型、工作区、计划、工具），外加会话行上的
 * 状态与消息数。资料页属于会话本身，而不是它所属的机器人。
 */
export interface SessionInfoView {
  id: string
  title: string
  botId?: string
  botName?: string
  projectId?: string
  projectName?: string
  /** 子 agent 的创建者；`undefined` 表示这是根会话。 */
  parent?: string
  purpose: SessionPurposeView
  mode: SessionModeView
  model: string
  cwd: string
  worktree?: string
  plan: {
    planning: boolean
    reason?: string
    approvedPlan?: string
  }
  /** `null` 表示不额外限制（允许全部工具）。 */
  toolAllow: string[] | null
  toolDeny: string[]
  status?: SessionStatus
  messageCount?: number
  createdAt?: number
  updatedAt?: number
}

/** 一次 turn 的 token 用量。 */
export interface UsageView {
  inputTokens: number
  outputTokens: number
  cachedInputTokens: number
  reasoningTokens: number
}

/** 与协议 `TurnStatus` 对齐的 turn 状态。 */
export type SessionTurnStatusView =
  | 'running'
  | 'completed'
  | 'cancelled'
  | 'max_steps'
  | 'failed'
  | 'interrupted'

/** 轨迹里的一次工具调用。 */
export interface SessionTurnToolView {
  id: string
  name: string
  status: ToolStatus
  summary?: string
  /** 工具调用的参数原文（已裁剪）。 */
  input?: string
  /** 对应的工具结果原文（已裁剪）；还没有结果时为空。 */
  output?: string
  durationMs?: number
  error: boolean
}

/** 资料页「调用轨迹」里的一轮。 */
export interface SessionTurnView {
  id: string
  seq: number
  status: SessionTurnStatusView
  startedAt: number
  finishedAt?: number
  usage: UsageView
  error?: string
  /** 这一轮的用户输入摘要；没有用户消息时为空。 */
  prompt?: string
  /** 这一轮的最终回复摘要；只有工具调用时为空。 */
  reply?: string
  /** 这一轮里按发生顺序排列的工具调用。 */
  tools: SessionTurnToolView[]
}

/** 资料页「工具」里的一行。 */
export interface ToolInfoView {
  name: string
  description: string
  readOnly: boolean
  /** 当前生效集合包含它。 */
  enabled: boolean
  /** 策略显式禁用；可以重新打开。 */
  denied: boolean
  /** 受用途 / 父会话 / bot 约束，当前不可启用。 */
  restricted: boolean
  /** 已加载 transcript 里的调用次数。 */
  calls: number
}

/** 项目资料页的数据。 */
export interface ProjectInfoView {
  id: string
  name: string
  root: string
  botId?: string
  botName?: string
  toolsAllow: string[] | null
  toolsDeny: string[]
  memoryMaxDocs: number
  memoryInjectBudgetTokens: number
  createdAt?: number
}

/** 项目根目录下实际注入的规则文件。 */
export interface ProjectRulesView {
  source: string
  path: string
  text: string
  truncated: boolean
}

/** 项目统计；按需从最近若干会话的 turn 聚合。 */
export interface ProjectStatsView {
  sessions: number
  messages: number
  turns: number
  activeSessions: number
  lastActiveAt?: number
  usage: UsageView
  /** 最近 14 天的 turn 数，最旧在前。 */
  activity: Array<{ day: string; count: number }>
  /** 单个会话的 turn / token 排行。 */
  topSessions: Array<{
    id: string
    title: string
    turns: number
    tokens: number
    updatedAt?: number
  }>
  /** 实际采样的会话数。 */
  sampledSessions: number
  /** 会话数或单会话 turn 数超过采样上限。 */
  partial: boolean
}

/** 供应商使用的上游协议。 */
export type ModelApiView = 'chat' | 'responses' | 'anthropic'
/** 供应商下的一个模型及其能力。 */
export interface ProviderModelView {
  id: string
  contextWindow: number
  maxOutputTokens: number
  supportsTools: boolean
  supportsReasoning: boolean
  supportsVision: boolean
  supportsVideo: boolean
  supportsPdf: boolean
  supportsStructuredOutput: boolean
  supportsWebSearch: boolean
  supportsSystemMessages: boolean
  /** 推理等级标签（从低到高）；空表示不分级。 */
  reasoningLevels: string[]
  enabled: boolean
}

/** 一个用户自管的模型供应商（信息页 / 设置页共用）。 */
export interface ModelProviderView {
  id: string
  name: string
  api: ModelApiView
  baseUrl: string
  /** 明文 key；设置页切换供应商后要回显（输入框默认掩码）。 */
  apiKey: string
  enabled: boolean
  models: ProviderModelView[]
}

/** 新建 / 编辑供应商的草稿。 */
export interface ProviderDraftView {
  id?: string
  name: string
  api: ModelApiView
  baseUrl: string
  apiKey?: string
  enabled: boolean
  models: ProviderModelView[]
}

export interface TaskView {
  id: string
  title: string
  status: TaskStatus
  botId?: string
  projectId?: string
  summary?: string
  /** 0–1；仅在运行中任务上使用。 */
  progress?: number
  createdAt: number
  updatedAt?: number
}

export interface TraceView {
  id: string
  title: string
  kind: TraceKind
  status: TraceStatus
  timestamp: number
  durationMs?: number
  detail?: string
  botId?: string
}

export interface NavItem {
  id: string
  label: string
  icon: NavIcon
  badge?: number
  hint?: string
  view?: ViewKey
}
