// 消息流的数据契约：只描述「一条会话里有什么」，不含播放时序与协议字段。
//
// 来源是 codex_ui 的 stream 契约（TranscriptItem / TurnBlock / DiffFile），
// 由 derive.ts 从 Codroid 的 MessageView 派生；组件只认这些类型，不读协议、
// 不读 store。

import type { ApprovalView } from '../../model'

export type StreamTone = 'info' | 'warning' | 'error'

/** 工具生命周期；`done` 覆盖协议里的 completed / success。 */
export type StreamToolStatus = 'pending' | 'running' | 'done' | 'failed'

/** 与工具活动组图标一一对应；比 Codroid 的 ToolKind 多两个展示分支。 */
export type StreamToolKind =
  | 'read'
  | 'command'
  | 'edit'
  | 'search'
  | 'mcp'
  | 'network'
  | 'other'

export interface StreamDiffLine {
  type: 'context' | 'add' | 'del'
  oldNo?: number
  newNo?: number
  text: string
}

export interface StreamDiffFile {
  path: string
  kind?: 'add' | 'update' | 'delete'
  additions: number
  deletions: number
  /** 行级差异；缺省时只显示统计行。 */
  diff?: StreamDiffLine[]
}

export interface StreamTool {
  id: string
  kind: StreamToolKind
  /** 折叠态一行文案，例如「执行了 npm test」。 */
  label: string
  /** 命令原文、文件路径等一行摘要，展开时显示。 */
  detail?: string
  status: StreamToolStatus
  durationMs?: number
  /** 命令仍在跑（拿到 session）；UI 显示「运行中」而不是「成功」。 */
  timedOut?: boolean
  /** 工具参数原文；没有输出时展开可见。 */
  input?: string
  output?: {
    label?: string
    text: string
    language?: string
    exit?: 'success' | 'failed'
  }
  /** 编辑类工具的单文件差异（汇总卡之外的逐条展示）。 */
  diff?: StreamDiffFile
}

export type StreamBlock =
  | { kind: 'markdown'; markdown: string; streaming: boolean }
  | { kind: 'reasoning'; text: string; streaming: boolean }
  | { kind: 'tool-group'; tools: StreamTool[]; open?: boolean }
  | { kind: 'edited-files'; files: StreamDiffFile[]; note?: string }
  | { kind: 'plain-output'; label: string; text: string }
  | {
      kind: 'command'
      command: string
      output: string
      status: 'running' | 'success' | 'failed'
    }
  | { kind: 'approval'; approval: ApprovalView }

export type StreamItem =
  | { kind: 'date'; id: string; label: string }
  | { kind: 'user'; id: string; text: string; error?: string }
  | { kind: 'notice'; id: string; tone: StreamTone; text: string; detail?: string }
  | {
      kind: 'turn'
      id: string
      status: 'streaming' | 'complete' | 'interrupted'
      /** 完成后的固定耗时；流式期间由 TurnMeta 自己计时。 */
      durationMs?: number
      startedAt?: number
      blocks: StreamBlock[]
      /** 原始消息，用于重试与 model 详情；组件不修改它。 */
      messageId: string
      error?: string
    }
