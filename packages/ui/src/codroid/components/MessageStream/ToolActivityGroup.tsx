// 工具活动组：折叠时一行摘要（图标 + 文本），展开后逐条列出。
// 命令行的输出卡片可继续展开；编辑行可展开 diff。
// props 只接收「已经在流里出现」的工具；事件顺序由 derive.ts 决定。

import { useState } from 'react'
import {
  ChevronDownIcon,
  ChevronRightIcon,
  FileCodeIcon,
  FileIcon,
  PencilIcon,
  SearchIcon,
  ShieldQuestionIcon,
  SpinnerIcon,
  TerminalIcon,
  WrenchIcon2,
  XIcon,
} from '../../icons'
import { t } from '../../i18n'
import { CommandOutput } from './CommandOutput'
import { DiffPreview } from './DiffPreview'
import { toolGroupSummary } from './derive'
import type { StreamTool, StreamToolKind } from './stream-types'

interface ToolActivityGroupProps {
  tools: StreamTool[]
  /** 宿主给的兜底摘要；缺省时按已出现的工具类别生成。 */
  summary?: string
  defaultOpen?: boolean
}

const kindIcon: Record<StreamToolKind, typeof FileIcon> = {
  read: FileIcon,
  command: TerminalIcon,
  edit: PencilIcon,
  search: SearchIcon,
  mcp: ShieldQuestionIcon,
  network: ShieldQuestionIcon,
  other: WrenchIcon2,
}

export function ToolActivityGroup({
  tools,
  summary,
  defaultOpen = false,
}: ToolActivityGroupProps) {
  const [open, setOpen] = useState(defaultOpen)
  const [expanded, setExpanded] = useState<Record<string, boolean>>({})

  const isExpanded = (tool: StreamTool) =>
    expanded[tool.id] ?? (open && Boolean(tool.output || tool.diff))

  if (tools.length === 0) {
    return null
  }

  return (
    <div className="cx-stream cx-tools" data-open={open}>
      <button
        className="cx-tools__head"
        type="button"
        onClick={() => setOpen((value) => !value)}
        aria-expanded={open}
      >
        <span className="cx-tools__glyphs" aria-hidden="true">
          {tools.some((tool) => tool.kind === 'read') && (
            <FileIcon size={15} strokeWidth={1.7} />
          )}
          {tools.some((tool) => tool.kind === 'command') && (
            <TerminalIcon size={15} strokeWidth={1.7} />
          )}
          {tools.some((tool) => tool.kind === 'edit') && (
            <PencilIcon size={15} strokeWidth={1.7} />
          )}
        </span>
        <span className="cx-tools__summary">
          {toolGroupSummary(tools) || summary || t('session.working')}
        </span>
        <ChevronDownIcon className="cx-tools__chevron" size={15} />
      </button>

      {open && (
        <div className="cx-tools__body">
          {tools.map((tool) => {
            const Icon = kindIcon[tool.kind]
            const rowExpanded = isExpanded(tool)
            const hasDetail = Boolean(
              tool.output || tool.diff || (tool.kind === 'read' && tool.detail) || tool.input,
            )
            return (
              <div className="cx-tool" key={tool.id} data-status={tool.status}>
                <button
                  className="cx-tool__row"
                  type="button"
                  onClick={() =>
                    hasDetail &&
                    setExpanded((value) => ({ ...value, [tool.id]: !rowExpanded }))
                  }
                  aria-expanded={hasDetail ? rowExpanded : undefined}
                >
                  <span className="cx-tool__icon">
                    <Icon size={15} strokeWidth={1.7} />
                  </span>
                  <span className="cx-tool__label">{tool.label}</span>
                  {tool.detail && tool.kind === 'command' && (
                    <span className="cx-tool__detail">{tool.detail}</span>
                  )}
                  {tool.durationMs !== undefined && tool.status !== 'running' && (
                    <span className="cx-tool__duration">
                      {Math.max(1, Math.round(tool.durationMs))}ms
                    </span>
                  )}
                  <span className="cx-tool__status" aria-hidden="true">
                    {tool.status === 'running' ||
                    tool.status === 'pending' ||
                    tool.timedOut ? (
                      <SpinnerIcon size={13} className="cx-spin" />
                    ) : tool.status === 'failed' ? (
                      <XIcon size={13} className="cx-tool__failed" />
                    ) : null}
                  </span>
                  {hasDetail && (
                    <ChevronRightIcon
                      size={13}
                      className="cx-tool__chevron"
                      data-open={rowExpanded}
                    />
                  )}
                </button>

                {rowExpanded && (
                  <div className="cx-tool__expand">
                    {tool.kind === 'read' && tool.detail && (
                      <div className="cx-tool__path">
                        <FileCodeIcon size={13} />
                        <span>{tool.detail}</span>
                      </div>
                    )}
                    {tool.output && (
                      <CommandOutput
                        label={tool.output.label}
                        text={tool.output.text}
                        status={
                          tool.timedOut || tool.status === 'running'
                            ? 'running'
                            : tool.output.exit ?? 'success'
                        }
                      />
                    )}
                    {!tool.output && tool.input?.trim() && (
                      <div className="cx-tool__input">
                        <span className="cx-tool__input-label">
                          {t('session.toolInput')}
                        </span>
                        <pre className="cx-tool__input-pre cx-scroll">{tool.input.trim()}</pre>
                      </div>
                    )}
                    {tool.diff && (
                      <div className="cx-tool__diff">
                        <DiffPreview file={tool.diff} />
                      </div>
                    )}
                  </div>
                )}
              </div>
            )
          })}
        </div>
      )}
    </div>
  )
}
import './tool-activity.css'
import './command-output.css'
import './diff-preview.css'
