import type { ReactNode } from 'react'
import { useCallback, useEffect, useRef, useState } from 'react'
import { t, useI18n } from '../../i18n'
import type {
  ApprovalOptionView,
  ApprovalView,
  MessageView,
  SessionModeView,
} from '../../model'
import { Composer } from '../Composer/Composer'
import { MessageList } from '../MessageList/MessageList'
import styles from './BotChatView.module.css'

/**
 * 机器人聊天输入框的默认提示。
 *
 * 返回当前语言的文案；供不在组件树里的调用方（渲染层）在渲染期取值，
 * 不能改成模块级常量，否则会在导入时冻结语言。
 */
export function botChatPlaceholder(): string {
  return t('bot.chatPlaceholder')
}

export interface BotChatViewProps {
  messages: MessageView[]
  typing?: boolean
  typingLabel?: string
  composerValue: string
  onComposerChange: (value: string) => void
  onComposerSubmit: (value: string) => void
  onStop?: () => void
  onAttach?: () => void
  busy?: boolean
  composerDisabled?: boolean
  /** 机器人对话背后的 session 同样有执行模式与计划开关。 */
  mode?: SessionModeView
  onModeChange?: (mode: SessionModeView) => void
  planning?: boolean
  onPlanningChange?: (planning: boolean) => void
  modeDisabled?: boolean
  onApprove?: (
    approval: ApprovalView,
    option?: ApprovalOptionView,
    answer?: string,
  ) => void
  onDeny?: (approval: ApprovalView) => void
  /** 点击失败消息末尾的红色感叹号时重发。 */
  onRetry?: (message: MessageView) => void
  /** 点执行卡片时推入会话页。 */
  onOpenSession?: (sessionId: string) => void
  /** 点 bot 间消息卡片时跳到另一个 bot。 */
  onOpenBot?: (botId: string) => void
  emptyState?: ReactNode
  /** 会话身份；切换会话时消息流回到最新消息。 */
  resetKey?: string | null
  /** 头部胶囊是否悬浮在消息流之上；默认悬浮。 */
  overlayCapsule?: boolean
  className?: string
}

/**
 * 机器人聊天视图：IM 形态的对话页。
 *
 * 与项目会话的 `ConversationView` 是两个组件，差别在身份与语气：机器人是对话主体，
 * 输入框面向「您有什么安排，直接跟我说？」；执行模式/计划开关两者共用，因为机器人
 * 对话背后同样是一条受权限与沙箱约束的 session。
 *
 * 顶部身份栏不在这里画：放进路由栈时胶囊由栈统一渲染。
 */
export function BotChatView({
  messages,
  typing,
  typingLabel,
  composerValue,
  onComposerChange,
  onComposerSubmit,
  onStop,
  onAttach,
  busy,
  composerDisabled,
  mode,
  onModeChange,
  planning,
  onPlanningChange,
  modeDisabled,
  onApprove,
  onDeny,
  onRetry,
  onOpenSession,
  onOpenBot,
  emptyState,
  resetKey,
  overlayCapsule = true,
  className,
}: BotChatViewProps) {
  const { t: translate } = useI18n()
  // 输入区悬浮：量真实高度交给消息流做底部留白与淡出带。
  const dockRef = useRef<HTMLDivElement>(null)
  const [dockHeight, setDockHeight] = useState(0)

  const measureDock = useCallback(() => {
    const node = dockRef.current
    if (!node) return
    const next = node.offsetHeight
    setDockHeight((current) => (current === next ? current : next))
  }, [])

  useEffect(() => {
    const node = dockRef.current
    if (!node) return
    measureDock()
    const observer = new ResizeObserver(measureDock)
    observer.observe(node)
    return () => observer.disconnect()
  }, [measureDock])

  return (
    <div className={[styles.view, className ?? ''].filter(Boolean).join(' ')}>
      <div className={styles.body}>
      <MessageList
        messages={messages}
        typing={typing}
        typingLabel={typingLabel}
        emptyState={emptyState}
        onApprove={onApprove}
        onDeny={onDeny}
        onRetry={onRetry}
        onOpenSession={onOpenSession}
        onOpenBot={onOpenBot}
        resetKey={resetKey}
        edgeTop={overlayCapsule ? 'var(--route-header-h, 56px)' : undefined}
        edgeFoot={dockHeight === 0 ? undefined : dockHeight}
      />
      <div ref={dockRef} className={styles.dock}>
      <Composer
        value={composerValue}
        onChange={onComposerChange}
        onSubmit={onComposerSubmit}
        onStop={onStop}
        onAttach={onAttach}
        busy={busy}
        disabled={composerDisabled}
        placeholder={translate('bot.chatPlaceholder')}
        mode={mode}
        onModeChange={onModeChange}
        planning={planning}
        onPlanningChange={onPlanningChange}
        modeDisabled={modeDisabled}
      />
      </div>
      </div>
    </div>
  )
}
