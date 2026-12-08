import type { ReactNode } from 'react'
import { useCallback, useEffect, useRef, useState } from 'react'
import type {
  ApprovalOptionView,
  ApprovalView,
  AvatarView,
  MessageView,
  PresenceStatus,
  SessionModeView,
} from '../../model'
import { Composer } from '../Composer/Composer'
import { ConversationHeader } from '../ConversationHeader/ConversationHeader'
import { SessionThread } from '../SessionThread/SessionThread'
import styles from './ConversationView.module.css'

export interface ConversationViewProps {
  title: string
  subtitle?: string
  avatar?: AvatarView
  avatarId?: string
  avatarName?: string
  status?: PresenceStatus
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
  /** 输入框下方的执行模式；未提供时隐藏。 */
  mode?: SessionModeView
  onModeChange?: (mode: SessionModeView) => void
  /** 计划模式独立开关。 */
  planning?: boolean
  onPlanningChange?: (planning: boolean) => void
  modeDisabled?: boolean
  onApprove?: (
    approval: ApprovalView,
    option?: ApprovalOptionView,
    answer?: string,
  ) => void
  onDeny?: (approval: ApprovalView) => void
  /** 打开会话时补载的 pending approval；渲染在消息流末尾。 */
  approvals?: ApprovalView[]
  /** 会话是否正在运行；计划里的 in_progress 只在运行中保留。 */
  running?: boolean
  /** 点击失败消息末尾的红色感叹号时重发。 */
  onRetry?: (message: MessageView) => void
  /** 头部信息按钮，用于打开详情页。 */
  onInfo?: () => void
  /**
   * 是否自带头部。放进路由栈时传 `false`：胶囊由栈统一渲染，
   * 页面再画一个就会出现两套头部。
   */
  showHeader?: boolean
  /** 栈内会话页的返回键（仅 `showHeader` 为真时生效）。 */
  onBack?: () => void
  /** 只读执行页：隐藏输入框。 */
  composerHidden?: boolean
  emptyState?: ReactNode
  /** 会话身份；切换会话时消息流回到最新消息。 */
  resetKey?: string | null
  /** 头部胶囊是否悬浮在消息流之上（由路由栈决定）；默认悬浮。 */
  overlayCapsule?: boolean
  className?: string
}

/** 完整会话视图：材质头部 + 居中消息流 + 浮动输入区。 */
export function ConversationView({
  title,
  subtitle,
  avatar,
  avatarId,
  avatarName,
  status,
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
  approvals,
  running,
  onRetry,
  onInfo,
  showHeader = true,
  onBack,
  composerHidden = false,
  emptyState,
  resetKey,
  overlayCapsule = true,
  className,
}: ConversationViewProps) {
  // 输入区悬浮在消息流之上：内容从它下面滚过、靠近时淡出。
  // 深度不能用固定值（多行输入会变高），这里量真实高度传给消息流。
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
  }, [measureDock, composerHidden])
  return (
    <div className={[styles.view, className ?? ''].filter(Boolean).join(' ')}>
      {showHeader ? (
        <ConversationHeader
          title={title}
          subtitle={subtitle}
          avatar={avatar}
          avatarId={avatarId}
          avatarName={avatarName}
          status={status}
          onInfo={onInfo}
          onBack={onBack}
        />
      ) : null}
      {/* 消息流铺满整页，输入区浮在它上面：内容可以滚到输入区背后，
          靠近边缘时由 ScrollArea 的淡出带渐隐（Telegram 的做法）。 */}
      <div className={styles.body}>
        <SessionThread
          messages={messages}
          approvals={approvals}
          running={running}
          typing={typing}
          typingLabel={typingLabel}
          emptyState={emptyState}
          onApprove={onApprove}
          onDeny={onDeny}
          onRetry={onRetry}
          resetKey={resetKey}
          edgeTop={overlayCapsule ? 'var(--route-header-h, 56px)' : undefined}
          edgeFoot={composerHidden || dockHeight === 0 ? undefined : dockHeight}
        />
        {composerHidden ? null : (
          <div ref={dockRef} className={styles.dock}>
            <Composer
              value={composerValue}
              onChange={onComposerChange}
              onSubmit={onComposerSubmit}
              onStop={onStop}
              onAttach={onAttach}
              busy={busy}
              disabled={composerDisabled}
              mode={mode}
              onModeChange={onModeChange}
              planning={planning}
              onPlanningChange={onPlanningChange}
              modeDisabled={modeDisabled}
            />
          </div>
        )}
      </div>
    </div>
  )
}
