import { useI18n } from '../../i18n'
import type { MessageView } from '../../model'
import { formatClock } from '../../utils/format'
import { Avatar } from '../Avatar/Avatar'
import { Markdown } from '../MessageStream/Markdown'
import styles from './MessageBubble.module.css'

export interface MessageBubbleProps {
  message: MessageView
  showTime?: boolean
  /** 是否显示助手头像；默认不显示，让消息流更安静。 */
  showAvatar?: boolean
  /** 点击失败消息末尾的红色感叹号时重发。 */
  onRetry?: (message: MessageView) => void
  className?: string
}

/** 单条消息气泡；用户右侧蓝色，助手左侧灰色，系统消息居中。 */
export function MessageBubble({
  message,
  showTime = true,
  showAvatar = false,
  onRetry,
  className,
}: MessageBubbleProps) {
  const { t } = useI18n()
  const seenParagraphs = new Map<string, number>()
  const paragraphs = message.content
    .split(/\n{2,}/)
    .filter(Boolean)
    .map((text) => {
      const seen = seenParagraphs.get(text) ?? 0
      seenParagraphs.set(text, seen + 1)
      return { key: `${message.id}:${seen}:${text}`, text }
    })
  const meta = message.status === 'sending' ? t('session.sending') : null

  if (message.role === 'system') {
    return (
      <div
        className={[styles.system, className ?? ''].filter(Boolean).join(' ')}
      >
        <span>{message.content}</span>
      </div>
    )
  }

  const isUser = message.role === 'user'
  const avatar = message.author
  const failed = message.status === 'error'
  const detail = message.error ?? t('session.sendFailedRetry')
  // 助手的一个 turn 可能包含多个模型步骤（思考 → 正文 → 工具 → 思考 → 正文）。
  // `message.reasoning` / `message.content` 是拼接后的总文本，直接用会把
  // 多步内容压成一段；这里按 `parts` 的顺序分别渲染各个片段。
  const textSegments = isUser
    ? []
    : (message.parts ?? []).flatMap((part) => {
        // 判别式在 filter 之后会丢失；在 flatMap 里收窄，避免对工具片段
        // 读取不存在的 `text`。
        if (part.kind !== 'reasoning' && part.kind !== 'content') {
          return []
        }
        if (!part.text.trim()) {
          return []
        }
        return [
          {
            key: `${part.kind}:${part.id}`,
            kind: part.kind,
            text: part.text,
          },
        ]
      })
  const segmented = textSegments.length > 1
  // 失败不另起一条错误消息：在消息末尾挂一个红色感叹号，悬停看详情，点击重发。
  const retryBadge = failed ? (
    <button
      type="button"
      className={styles.retry}
      title={detail}
      aria-label={
        message.error
          ? t('session.failedRetryAria', { detail: message.error })
          : t('session.sendFailedRetry')
      }
      onClick={() => onRetry?.(message)}
    >
      !
    </button>
  ) : null

  return (
    <div
      className={[styles.row, className ?? ''].filter(Boolean).join(' ')}
      data-role={isUser ? 'user' : 'assistant'}
    >
      {!isUser && avatar && showAvatar ? (
        <span className={styles.avatar}>
          <Avatar
            id={avatar.id}
            name={avatar.name}
            imageUrl={avatar.avatar?.imageUrl}
            emoji={avatar.avatar?.emoji}
            color={avatar.avatar?.color}
            shape={avatar.avatar?.shape}
            eye={avatar.avatar?.eye}
            size={26}
          />
        </span>
      ) : null}
      <div className={styles.column}>
        {segmented
          ? textSegments.map((segment) =>
              segment.kind === 'reasoning' ? (
                <details key={segment.key} className={styles.reasoning}>
                  <summary className={styles.reasoningSummary}>
                    {t('session.thinkingProcess')}
                  </summary>
                  <div className={`${styles.reasoningBody} selectableText`}>
                    {segment.text}
                  </div>
                </details>
              ) : (
                <div
                  key={segment.key}
                  className={`${styles.bubble} selectableText`}
                >
                  <Markdown compact>{segment.text}</Markdown>
                </div>
              ),
            )
          : null}
        {segmented ? null : !isUser && message.reasoning ? (
          <details className={styles.reasoning}>
            <summary className={styles.reasoningSummary}>
              {t('session.thinkingProcess')}
            </summary>
            <div className={`${styles.reasoningBody} selectableText`}>
              {message.reasoning}
            </div>
          </details>
        ) : null}
        {segmented ? null : message.content.trim() || failed ? (
          <div className={styles.bubbleRow}>
            {isUser ? retryBadge : null}
            {message.content.trim() ? (
              <div className={`${styles.bubble} selectableText`}>
                {isUser ? (
                  paragraphs.map((paragraph) => (
                    <p key={paragraph.key} className={styles.paragraph}>
                      {paragraph.text}
                    </p>
                  ))
                ) : (
                  // 机器人的回复是 Markdown；用户输入保持纯文本，避免把普通
                  // 文本里的 `*` / `_` 当成格式吞掉。
                  <Markdown compact>{message.content}</Markdown>
                )}
              </div>
            ) : null}
            {isUser ? null : retryBadge}
          </div>
        ) : null}
        {showTime || meta ? (
          <div className={styles.meta}>
            {showTime ? <span>{formatClock(message.timestamp)}</span> : null}
            {meta ? <span className={styles.status}>{meta}</span> : null}
          </div>
        ) : null}
      </div>
    </div>
  )
}
