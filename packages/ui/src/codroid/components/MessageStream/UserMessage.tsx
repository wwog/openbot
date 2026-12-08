// 用户消息：右对齐气泡，正文按 Markdown 渲染，生成失败时挂重试徽标。
// 气泡宽度与正文栏同宽上限，长代码只在内部横向滚动。

import { useI18n } from '../../i18n'
import { ErrorBadge } from './ErrorBadge'
import { Markdown } from './Markdown'

interface UserMessageProps {
  text: string
  /** 发送失败详情；有值时在气泡下方显示红色重试按钮。 */
  error?: string
  onRetry?: () => void
}

export function UserMessage({ text, error, onRetry }: UserMessageProps) {
  const { t } = useI18n()
  const detail = error ?? t('session.sendFailedRetry')
  return (
    <div className="cx-stream cx-user">
      <div className="cx-user__bubble">
        <Markdown compact>{text}</Markdown>
      </div>
      {error ? (
        <button
          className="cx-user__error"
          type="button"
          title={detail}
          onClick={onRetry}
        >
          <ErrorBadge />
          <span>{detail}</span>
        </button>
      ) : null}
    </div>
  )
}
import './user-message.css'
