// 消息流派生：MessageView[] → StreamItem[]。
//
// 只做「协议字段 → 展示节点」的映射，不注册副作用、不读 store。
// 事件顺序以 `parts` 为权威；旧历史没有 parts 时按
// 「思考 → 工具 → 正文」回退。todo 片段不进入行内流，计划由会话底部
// 固定胶囊渲染（SessionThread 的 planDock）。

import { t } from '../../i18n'
import type {
  FileChangeView,
  MessagePartView,
  MessageView,
  ToolCallView,
  ToolKind,
} from '../../model'
import { formatDayLabel } from '../../utils/format'
import type {
  StreamBlock,
  StreamDiffFile,
  StreamDiffLine,
  StreamItem,
  StreamTool,
  StreamToolKind,
  StreamToolStatus,
} from './stream-types'

const TOOL_KIND: Record<ToolKind, StreamToolKind> = {
  read: 'read',
  write: 'edit',
  search: 'search',
  shell: 'command',
  network: 'network',
  other: 'other',
}

const TOOL_STATUS: Record<ToolCallView['status'], StreamToolStatus> = {
  pending: 'pending',
  running: 'running',
  success: 'done',
  error: 'failed',
}

function tailClip(value: string, max = 72): string {
  const flat = value.replace(/\s+/g, ' ').trim()
  if (flat.length <= max) {
    return flat
  }
  return `…${flat.slice(flat.length - max + 1)}`
}

function inputRecord(input?: string): Record<string, unknown> | null {
  if (!input) {
    return null
  }
  try {
    const value = JSON.parse(input) as unknown
    return value && typeof value === 'object'
      ? (value as Record<string, unknown>)
      : null
  } catch {
    return null
  }
}

function firstText(
  record: Record<string, unknown> | null,
  keys: string[],
): string | undefined {
  for (const key of keys) {
    const value = record?.[key]
    if (typeof value === 'string' && value.trim()) {
      return value.trim()
    }
  }
  return undefined
}

/** 工具行一行文案：服务端 presentation 优先，缺省按 kind 回退。 */
export function toolLabel(call: ToolCallView): string {
  if (call.title) {
    return call.subject ? `${call.title} · ${call.subject}` : call.title
  }
  const args = inputRecord(call.input)
  const command = firstText(args, ['command', 'cmd', 'script'])
  const path = firstText(args, [
    'path',
    'file',
    'file_path',
    'filePath',
    'target',
  ])
  const query = firstText(args, ['query', 'pattern', 'q', 'search', 'glob'])
  const url = firstText(args, ['url', 'href'])

  switch (call.kind) {
    case 'shell':
      return command
        ? t('session.ranCommandWith', { command: tailClip(command) })
        : t('session.ranCommand')
    case 'read':
      return path
        ? t('session.readFileWith', { path: tailClip(path) })
        : t('session.readFile')
    case 'write':
      return path
        ? t(
            /creat|new/i.test(call.name)
              ? 'session.createdFileWith'
              : 'session.editedFileWith',
            { path: tailClip(path) },
          )
        : t('session.editedFiles')
    case 'search':
      return query
        ? t('session.searchedWith', { query: tailClip(query, 56) })
        : t('session.searchedFiles')
    case 'network':
      return url
        ? t('session.fetchedWith', { url: tailClip(url, 56) })
        : t('session.fetched')
    default:
      return call.summary?.trim()
        ? t('session.toolWithDetail', {
            name: call.name,
            detail: tailClip(call.summary, 52),
          })
        : call.name
  }
}

/** 折叠摘要：只列已经出现过的工具类别，与真实 Codex 的累积一致。 */
export function toolGroupSummary(tools: StreamTool[]): string {
  const seen = new Set<StreamToolKind>()
  const parts: string[] = []
  for (const tool of tools) {
    if (seen.has(tool.kind)) {
      continue
    }
    seen.add(tool.kind)
    if (tool.kind === 'read') parts.push(t('session.streamRead'))
    else if (tool.kind === 'command') parts.push(t('session.streamRan'))
    else if (tool.kind === 'edit') parts.push(t('session.streamEdited'))
    else if (tool.kind === 'search') parts.push(t('session.streamSearched'))
    else parts.push(t('session.streamCalled'))
  }
  return parts.join(' ')
}

/** 服务端 unified diff → 行级预览。只认 `+` / `-` / ` ` 前缀。 */
function parseUnifiedDiff(raw: string): StreamDiffLine[] {
  const lines: StreamDiffLine[] = []
  let oldNo = 0
  let newNo = 0
  for (const line of raw.split('\n')) {
    if (line.startsWith('@@')) {
      const match = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line)
      if (match) {
        oldNo = Number(match[1])
        newNo = Number(match[2])
      }
      continue
    }
    if (
      !line ||
      line.startsWith('+++') ||
      line.startsWith('---') ||
      line.startsWith('diff ') ||
      line.startsWith('index ')
    ) {
      continue
    }
    if (line.startsWith('+')) {
      lines.push({ type: 'add', newNo, text: line.slice(1) })
      newNo += 1
    } else if (line.startsWith('-')) {
      lines.push({ type: 'del', oldNo, text: line.slice(1) })
      oldNo += 1
    } else {
      lines.push({
        type: 'context',
        oldNo: oldNo || undefined,
        newNo: newNo || undefined,
        text: line.startsWith(' ') ? line.slice(1) : line,
      })
      oldNo += 1
      newNo += 1
    }
  }
  return lines
}

function toDiffFile(change: FileChangeView): StreamDiffFile {
  return {
    path: change.path,
    kind: change.kind,
    additions: change.additions,
    deletions: change.deletions,
    diff: change.diff ? parseUnifiedDiff(change.diff) : undefined,
  }
}

function toStreamTool(call: ToolCallView): StreamTool {
  const output = call.output?.trim()
  const failed = call.status === 'error'
  // Codex 的折叠行先说结论再说对象：失败的命令显示「执行失败（cmd）」，
  // 而不是和成功时一样只看命令原文。用户扫一眼就知道这一步没成。
  const label =
    failed && call.kind === 'shell'
      ? `${t('session.streamRunFailed')}${call.subject ? `（${tailClip(call.subject, 56)}）` : ''}`
      : toolLabel(call)
  return {
    id: call.id,
    kind: TOOL_KIND[call.kind] ?? 'other',
    label,
    detail: call.subject ?? call.summary,
    status: TOOL_STATUS[call.status] ?? 'done',
    durationMs: call.durationMs,
    timedOut: call.timedOut,
    input: call.input,
    // 运行中的命令也要有输出卡：`display_output` 可能为空（还在跑），
    // 但「运行中」这个状态必须看得见。`exit` 只在终态有意义；运行中由
    // 渲染层看 `timedOut` / `status` 决定，这里不假装成功。
    output: output
      ? {
          label: call.kind === 'shell' ? 'Shell' : 'Output',
          text: output,
          exit: failed ? 'failed' : 'success',
        }
      : call.kind === 'shell' && call.timedOut
        ? { label: 'Shell', text: '', exit: 'success' }
        : undefined,
  }
}

/**
 * 把一段连续工具调用拆成流节点：
 * - 连续工具合成一个 tool-group（工具行可逐条展开）；
 * - fileChange 的变更汇总成 edited-files 卡，紧跟在该组之后；
 * - 同一路径在同一段里多次 patch 时以最后一次为准。
 */
function toolBlocks(calls: ToolCallView[]): StreamBlock[] {
  const tools: StreamTool[] = []
  const files: StreamDiffFile[] = []

  for (const call of calls) {
    tools.push(toStreamTool(call))
    for (const change of call.changes ?? []) {
      const file = toDiffFile(change)
      const index = files.findIndex((item) => item.path === file.path)
      if (index >= 0) {
        files[index] = file
      } else {
        files.push(file)
      }
    }
  }

  const blocks: StreamBlock[] = []
  if (tools.length > 0) {
    blocks.push({ kind: 'tool-group', tools })
  }
  if (files.length > 0) {
    blocks.push({ kind: 'edited-files', files })
  }
  return blocks
}

/** 没有 `parts` 的历史消息回退成顺序固定的片段。 */
function partsOf(message: MessageView): MessagePartView[] {
  if (message.parts && message.parts.length > 0) {
    return message.parts
  }
  const parts: MessagePartView[] = []
  const streaming = message.status === 'streaming'
  if (message.reasoning?.trim()) {
    parts.push({
      kind: 'reasoning',
      id: `reasoning:${message.id}`,
      text: message.reasoning,
      streaming,
    })
  }
  for (const call of message.toolCalls ?? []) {
    parts.push({ kind: 'tool', id: call.id, call })
  }
  if (message.content.trim()) {
    parts.push({
      kind: 'content',
      id: `content:${message.id}`,
      text: message.content,
      streaming,
    })
  }
  return parts
}

function blocksOf(message: MessageView): StreamBlock[] {
  const blocks: StreamBlock[] = []
  let tools: ToolCallView[] = []
  const active = message.status === 'streaming'

  const flushTools = () => {
    if (tools.length === 0) {
      return
    }
    blocks.push(...toolBlocks(tools))
    tools = []
  }

  for (const part of partsOf(message)) {
    if (part.kind === 'tool') {
      tools.push(part.call)
      continue
    }
    // 计划是会话级状态，固定在输入框上方，不插入行内。
    if (part.kind === 'todo') {
      continue
    }
    flushTools()
    const kind = part.kind === 'reasoning' ? 'reasoning' : 'markdown'
    const previous = blocks[blocks.length - 1]
    const previousText =
      previous?.kind === 'reasoning'
        ? previous.text
        : previous?.kind === 'markdown'
          ? previous.markdown
          : undefined
    if (previous && previous.kind === kind && previousText !== undefined) {
      // 相邻同类文本合并成一块：历史 transcript 每个 step 各落一条，逐条铺开
      // 会变成十几段重复的小标题。
      const merged = [previousText, part.text]
        .map((text) => text.trim())
        .filter(Boolean)
        .join('\n\n')
      const streaming = active && (part.streaming ?? previous.streaming)
      blocks[blocks.length - 1] =
        kind === 'reasoning'
          ? { kind: 'reasoning', text: merged, streaming }
          : { kind: 'markdown', markdown: merged, streaming }
      continue
    }
    if (kind === 'reasoning') {
      blocks.push({
        kind: 'reasoning',
        text: part.text,
        streaming: active && part.streaming === true,
      })
    } else {
      blocks.push({
        kind: 'markdown',
        markdown: part.text,
        streaming: active && part.streaming === true,
      })
    }
  }
  flushTools()

  if (message.approval) {
    blocks.push({ kind: 'approval', approval: message.approval })
  }
  return blocks
}

function sameDay(a: number, b: number): boolean {
  const left = new Date(a)
  const right = new Date(b)
  return (
    left.getFullYear() === right.getFullYear() &&
    left.getMonth() === right.getMonth() &&
    left.getDate() === right.getDate()
  )
}

/**
 * 消息列表 → 流节点。
 *
 * - 用户消息右对齐；
 * - assistant 消息变成 turn：思考、工具组、变更卡、正文按 parts 顺序；
 * - system 消息不进入流（工具结果属于工具卡），除非它带有正文
 *   —— 那种情况按 notice 展示；
 * - 跨天的消息前插入日期分割。
 */
export function deriveStream(messages: MessageView[]): StreamItem[] {
  const items: StreamItem[] = []
  let previousTimestamp: number | undefined

  for (const message of messages) {
    if (
      previousTimestamp !== undefined &&
      !sameDay(previousTimestamp, message.timestamp)
    ) {
      items.push({
        kind: 'date',
        id: `date:${message.id}`,
        label: formatDayLabel(message.timestamp),
      })
    }
    previousTimestamp = message.timestamp

    if (message.role === 'user') {
      if (!message.content.trim()) {
        continue
      }
      items.push({
        kind: 'user',
        id: message.id,
        text: message.content,
        error: message.error,
      })
      continue
    }

    if (message.role === 'system') {
      if (!message.content.trim()) {
        continue
      }
      items.push({
        kind: 'notice',
        id: message.id,
        tone: message.status === 'error' ? 'error' : 'info',
        text: message.content,
      })
      continue
    }

    const blocks = blocksOf(message)
    if (blocks.length === 0 && !message.error && message.status !== 'streaming') {
      continue
    }
    const startedAt = message.startedAt ?? message.timestamp
    const durationMs =
      message.completedAt && message.completedAt >= startedAt
        ? message.completedAt - startedAt
        : undefined
    items.push({
      kind: 'turn',
      id: message.id,
      messageId: message.id,
      status:
        message.status === 'streaming'
          ? 'streaming'
          : message.error
            ? 'interrupted'
            : 'complete',
      startedAt,
      durationMs,
      blocks,
      error: message.error,
    })
  }

  return items
}
