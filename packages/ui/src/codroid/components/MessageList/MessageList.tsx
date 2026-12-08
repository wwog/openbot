import type { ReactNode } from 'react'
import { Fragment, memo, useLayoutEffect, useRef } from 'react'
import { useI18n } from '../../i18n'
import type { ApprovalOptionView, ApprovalView, MessageView } from '../../model'
import { MINUTE, formatDayLabel } from '../../utils/format'
import { useStickToBottom } from '../../utils/useStickToBottom'
import { ApprovalCard } from '../MessageStream/ApprovalCard'
import { BotChatCard } from '../BotChatCard/BotChatCard'
import { EmptyThread } from '../EmptyThread/EmptyThread'
import { ScrollArea } from '../base'
import { MessageBubble } from '../MessageBubble/MessageBubble'
import { ToolCallCard } from '../ToolCallCard/ToolCallCard'
import { TypingIndicator } from '../TypingIndicator/TypingIndicator'
import styles from './MessageList.module.css'

export interface MessageListProps {
  messages: MessageView[]
  typing?: boolean
  typingLabel?: string
  emptyState?: ReactNode
  onApprove?: (
    approval: ApprovalView,
    option?: ApprovalOptionView,
    answer?: string,
  ) => void
  onDeny?: (approval: ApprovalView) => void
  /** 点击失败消息末尾的红色感叹号时重发。 */
  onRetry?: (message: MessageView) => void
  /** 机器人聊天卡片：推入卡片引用的执行会话。 */
  onOpenSession?: (sessionId: string) => void
  /** 点 bot 间消息卡片时跳到另一个 bot。 */
  onOpenBot?: (botId: string) => void
  /** 新消息到达时滚动到底部，默认开启。 */
  autoScroll?: boolean
  /** 会话身份；切换会话时强制回到最新消息。 */
  resetKey?: string | null
  /** 顶部悬浮层的深度；内容从它下面滚过并淡出。 */
  edgeTop?: number | string
  /** 底部悬浮层的深度；同样的淡出，并留出可滚到的空间。 */
  edgeFoot?: number | string
  className?: string
}

/** 同一自然日的分组键；按本地时区计算。 */
function dayKey(timestamp: number): string {
  const date = new Date(timestamp)
  return `${date.getFullYear()}-${date.getMonth()}-${date.getDate()}`
}

/** 消息流：气泡、工具调用、审批与输入指示器。 */
export const MessageList = memo(function MessageList({
  messages,
  typing = false,
  typingLabel,
  emptyState,
  onApprove,
  onDeny,
  onRetry,
  onOpenSession,
  onOpenBot,
  autoScroll = true,
  resetKey,
  edgeTop,
  edgeFoot,
  className,
}: MessageListProps) {
  const { t } = useI18n()
  const lastUserId = useRef<string | null>(null)
  const { scrollRef, contentRef, follow, snap, onScroll } = useStickToBottom({
    resetKey,
    enabled: autoScroll,
  })

  // 用户发出新消息时强制贴底；其余增量只在仍贴底时跟随。
  useLayoutEffect(() => {
    if (!autoScroll) {
      return
    }
    let lastUser: MessageView | undefined
    for (let index = messages.length - 1; index >= 0; index -= 1) {
      if (messages[index].role === 'user') {
        lastUser = messages[index]
        break
      }
    }
    if (lastUser && lastUser.id !== lastUserId.current) {
      lastUserId.current = lastUser.id
      snap()
      return
    }
    follow()
  }, [messages, autoScroll, follow, snap])

  if (messages.length === 0) {
    return (
      <div
        className={[styles.empty, className ?? ''].filter(Boolean).join(' ')}
      >
        {emptyState ?? <EmptyThread />}
      </div>
    )
  }

  return (
    /* glissé 的 ScrollArea：气泡从顶部胶囊与底部输入区下面滚过并淡出。 */
    <ScrollArea
      ref={scrollRef as never}
      className={[styles.list, className ?? ''].filter(Boolean).join(' ')}
      bar={edgeTop}
      foot={edgeFoot}
      role="log"
      aria-label={t('session.messageListAria')}
      aria-live="polite"
      onScroll={onScroll}
    >
      <div ref={contentRef} className={styles.inner}>
        {messages.map((message, index) => {
          const hasTools = Boolean(message.toolCalls?.length)
          const hasApproval = Boolean(message.approval)
          const hasCards = Boolean(message.botCards?.length)
          const hasText = message.content.trim().length > 0
          const hasReasoning = Boolean(message.reasoning?.trim())
          // 只有卡片/工具的消息不画空气泡；系统行也一样，避免卡片上方多一个
          // 空白气泡。
          const showBubble =
            hasText ||
            hasReasoning ||
            (!hasTools &&
              !hasApproval &&
              (!hasCards || message.role === 'user'))
          // 同一角色连续发言只在末尾留一个时间，避免每行气泡下面都挂时间。
          const next = messages[index + 1]
          const previous = messages[index - 1]
          const showDay =
            !previous ||
            dayKey(previous.timestamp) !== dayKey(message.timestamp)
          const showTime =
            !next ||
            next.role !== message.role ||
            next.timestamp - message.timestamp > 5 * MINUTE
          if (
            message.role !== 'user' &&
            message.status !== 'error' &&
            !hasText &&
            !hasReasoning &&
            !hasTools &&
            !hasApproval &&
            !hasCards
          ) {
            return null
          }
          return (
            <Fragment key={message.id}>
              {showDay ? (
                <div className={styles.day}>
                  {formatDayLabel(message.timestamp)}
                </div>
              ) : null}
              <div className={styles.group} data-role={message.role}>
                {showBubble ? (
                  <MessageBubble
                    message={message}
                    showTime={showTime}
                    onRetry={onRetry}
                  />
                ) : null}
                {hasCards ? (
                  <div className={styles.cards} data-role={message.role}>
                    <BotChatCard
                      cards={message.botCards ?? []}
                      onOpenSession={onOpenSession}
                      onOpenBot={onOpenBot}
                    />
                  </div>
                ) : null}
                {hasTools ? (
                  <div className={styles.tools} data-role={message.role}>
                    {message.toolCalls?.map((call) => (
                      <ToolCallCard key={call.id} call={call} />
                    ))}
                  </div>
                ) : null}
                {message.approval ? (
                  <div className={styles.tools} data-role={message.role}>
                    <ApprovalCard
                      approval={message.approval}
                      onApprove={onApprove}
                      onDeny={onDeny}
                    />
                  </div>
                ) : null}
              </div>
            </Fragment>
          )
        })}
        {typing ? <TypingIndicator label={typingLabel} /> : null}
      </div>
    </ScrollArea>
  )
})
