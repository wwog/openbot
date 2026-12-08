// 消息流：把 derive 出来的节点按顺序排成 Codex 的节奏。
// 不读业务状态、不连服务；贴底滚动由上层 SessionThread 提供 ref，
// 这里只负责内容排版与「回到底部」浮标。

import type { ReactNode, Ref } from 'react'
import { ArrowDownIcon } from '../../icons'
import { useI18n } from '../../i18n'
import { ApprovalCard } from './ApprovalCard'
import { CommandOutput } from './CommandOutput'
import { EditedFilesCard } from './EditedFilesCard'
import { ErrorBadge } from './ErrorBadge'
import { Markdown } from './Markdown'
import { PlainOutputCard } from './PlainOutputCard'
import { ReasoningBlock } from './ReasoningBlock'
import { DateDivider, NoticeRow, TurnActions } from './StreamRows'
import { ToolActivityGroup } from './ToolActivityGroup'
import { TurnMeta } from './TurnMeta'
import { UserMessage } from './UserMessage'
import { IosButton } from './ios-controls'
import { ScrollArea } from '../base'
import type { ApprovalOptionView, ApprovalView } from '../../model'
import type { StreamBlock, StreamItem } from './stream-types'
import './stream-tokens.css'
import './stream-parts.css'
import './transcript.css'

export interface TranscriptProps {
  items: StreamItem[]
  /** 滚动容器的 ref；由 SessionThread 的贴底 hook 提供。 */
  scrollRef?: Ref<HTMLDivElement>
  /** 内容容器的 ref；贴底 hook 观察它的尺寸变化。 */
  contentRef?: Ref<HTMLDivElement>
  onScroll?: () => void
  /** 给指定节点加导航锚点（用户消息导航轨用）。 */
  anchorOf?: (item: StreamItem) => string | undefined
  /** 是否显示「回到底部」浮标。 */
  showJump?: boolean
  onJump?: () => void
  onOpenFile?: (path: string, line?: number) => void
  /** 消息正文失败后的重试入口；参数是被重试的消息 id。 */
  onRetry?: (messageId: string) => void
  onApprove?: (
    approval: ApprovalView,
    option?: ApprovalOptionView,
    answer?: string,
  ) => void
  onDeny?: (approval: ApprovalView) => void
  /** 回合底部「从头重放」；不传时菜单只剩复制。 */
  onRestart?: () => void
  /** 追加在流末尾的内容（例如 typing 指示器 / 追加审批卡）。 */
  footer?: ReactNode
  /**
   * 顶部悬浮层（路由胶囊）的深度；内容会从它下面滚过并逐渐淡出。
   * 传 CSS 长度或数字（px）；缺省时不空出、不淡出。
   */
  edgeTop?: number | string
  /**
   * 底部悬浮层（输入区）的深度；同样的淡出处理，并给底部留出可滚到的空间。
   */
  edgeFoot?: number | string
}

function CommandBlockView({ block }: { block: StreamBlock }) {
  if (block.kind !== 'command') {
    return null
  }
  return (
    <div className="cx-cmdblock">
      <div className="cx-cmdblock__head">
        <code>{block.command}</code>
      </div>
      <CommandOutput
        label="Shell"
        text={`$ ${block.command}\n${block.output}`}
        status={block.status}
      />
    </div>
  )
}

function BlockView({
  block,
  onOpenFile,
  onApprove,
  onDeny,
}: {
  block: StreamBlock
  onOpenFile?: (path: string, line?: number) => void
  onApprove?: (
    approval: ApprovalView,
    option?: ApprovalOptionView,
    answer?: string,
  ) => void
  onDeny?: (approval: ApprovalView) => void
}) {
  switch (block.kind) {
    case 'markdown':
      if (!block.markdown.trim()) {
        return null
      }
      return (
        <Markdown streaming={block.streaming} onOpenFile={onOpenFile}>
          {block.markdown}
        </Markdown>
      )

    case 'reasoning':
      if (!block.text.trim()) {
        return null
      }
      return <ReasoningBlock text={block.text} streaming={block.streaming} />

    case 'tool-group':
      return <ToolActivityGroup tools={block.tools} defaultOpen={block.open} />

    case 'edited-files':
      return <EditedFilesCard files={block.files} />

    case 'plain-output':
      if (!block.text.trim()) {
        return null
      }
      return <PlainOutputCard label={block.label} text={block.text} />

    case 'command':
      return <CommandBlockView block={block} />

    case 'approval':
      return (
        <ApprovalCard
          approval={block.approval}
          onApprove={onApprove}
          onDeny={onDeny}
        />
      )

    default:
      return null
  }
}

function TurnView({
  item,
  onOpenFile,
  onRetry,
  onRestart,
  onApprove,
  onDeny,
}: {
  item: Extract<StreamItem, { kind: 'turn' }>
  onOpenFile?: (path: string, line?: number) => void
  onRetry?: (messageId: string) => void
  onRestart?: () => void
  onApprove?: (
    approval: ApprovalView,
    option?: ApprovalOptionView,
    answer?: string,
  ) => void
  onDeny?: (approval: ApprovalView) => void
}) {
  const copyMarkdown = item.blocks
    .map((block) => {
      if (block.kind === 'markdown') return block.markdown
      if (block.kind === 'reasoning') return block.text
      if (block.kind === 'edited-files') {
        return block.files.map((file) => `- ${file.path}`).join('\n')
      }
      return ''
    })
    .filter(Boolean)
    .join('\n\n')

  return (
    <section className="cx-turn" aria-label="Assistant reply">
      <TurnMeta
        status={item.status}
        startedAt={item.startedAt}
        durationMs={item.durationMs}
      />
      {item.blocks.map((block, index) => (
        <BlockView
          key={`${item.id}-${block.kind}-${index}`}
          block={block}
          onOpenFile={onOpenFile}
          onApprove={onApprove}
          onDeny={onDeny}
        />
      ))}
      {item.error ? (
        <div className="cx-turn__error">
          <button
            type="button"
            className="cx-turn__error-button"
            title={item.error}
            onClick={() => onRetry?.(item.messageId)}
          >
            <ErrorBadge />
            <span>{item.error}</span>
          </button>
        </div>
      ) : null}
      {item.status !== 'streaming' && copyMarkdown.trim() ? (
        <TurnActions markdown={copyMarkdown} onRestart={onRestart} />
      ) : null}
    </section>
  )
}

function ItemView({
  item,
  onOpenFile,
  onRetry,
  onRestart,
  onApprove,
  onDeny,
}: {
  item: StreamItem
  onOpenFile?: (path: string, line?: number) => void
  onRetry?: (messageId: string) => void
  onRestart?: () => void
  onApprove?: (
    approval: ApprovalView,
    option?: ApprovalOptionView,
    answer?: string,
  ) => void
  onDeny?: (approval: ApprovalView) => void
}) {
  if (item.kind === 'date') return <DateDivider label={item.label} />
  if (item.kind === 'user') {
    return (
      <UserMessage
        text={item.text}
        error={item.error}
        onRetry={() => onRetry?.(item.id)}
      />
    )
  }
  if (item.kind === 'notice') {
    return <NoticeRow tone={item.tone} text={item.text} detail={item.detail} />
  }
  return (
    <TurnView
      item={item}
      onOpenFile={onOpenFile}
      onRetry={onRetry}
      onRestart={onRestart}
      onApprove={onApprove}
      onDeny={onDeny}
    />
  )
}

/** 消息流主体：滚动交给调用方，浮标与内容节奏由这里统一。 */
export function Transcript({
  items,
  scrollRef,
  contentRef,
  onScroll,
  anchorOf,
  showJump = false,
  onJump,
  onOpenFile,
  onRetry,
  onRestart,
  onApprove,
  onDeny,
  footer,
  edgeTop,
  edgeFoot,
}: TranscriptProps) {
  const { t } = useI18n()

  return (
    <div className="cx-stream cx-transcript-wrap">
      {/* glissé 的 ScrollArea 就是 Telegram 这套：内容在顶栏 / 输入区下面滚过，
          越靠近边缘越模糊、越淡；bar/foot 决定空出的深度与淡出带的高度。
          滚动容器与 ref 都落在它内部的 .lg-scroll-view 上，贴底逻辑不变。 */}
      <ScrollArea
        ref={scrollRef as never}
        className="cx-transcript"
        bar={edgeTop}
        foot={edgeFoot}
        onScroll={onScroll}
      >
        <div className="cx-transcript__inner" ref={contentRef}>
          {items.map((item) => {
            const anchor = anchorOf?.(item)
            const view = (
              <ItemView
                item={item}
                onOpenFile={onOpenFile}
                onRetry={onRetry}
                onRestart={onRestart}
                onApprove={onApprove}
                onDeny={onDeny}
              />
            )
            return anchor ? (
              <div key={item.id} data-thread-nav-anchor={anchor}>
                {view}
              </div>
            ) : (
              <div key={item.id}>{view}</div>
            )
          })}
          {footer}
        </div>
      </ScrollArea>

      {showJump && (
        <div className="cx-transcript__jump">
          <IosButton
            variant="glass"
            icon={<ArrowDownIcon size={16} strokeWidth={1.9} />}
            aria-label={t('session.streamScrollToBottom')}
            onClick={onJump}
          />
        </div>
      )}
    </div>
  )
}
