// 会话消息流容器：Codex 的居中阅读宽度 + 贴底滚动 + 只在贴底时自动跟随。
//
// 消息节点本身由 MessageStream/Transcript 渲染（迁移自 codex_ui 的 stream
// 组件）；这里保留 Codroid 特有的三件事：计划胶囊停靠、左侧用户消息导航、
// 待审批补载队列。Bot 聊天仍走气泡列表，不使用本组件。

import type { ReactNode } from 'react'
import {
  memo,
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react'
import { useI18n } from '../../i18n'
import type {
  ApprovalOptionView,
  ApprovalView,
  MessageView,
  TodoItemView,
} from '../../model'
import { useStickToBottom } from '../../utils/useStickToBottom'
import { ApprovalCard } from '../MessageStream/ApprovalCard'
import { deriveStream } from '../MessageStream/derive'
import { Transcript } from '../MessageStream/Transcript'
import {
  type SessionThreadActions,
  SessionThreadActionsContext,
} from './actions'
import styles from './SessionThread.module.css'
import { ThreadNavRail, type ThreadNavItem } from './ThreadNavRail'
import { TodoPlan } from './TodoPlan'

export interface SessionThreadProps {
  messages: MessageView[]
  /**
   * 还没有内嵌到消息里的待审批请求。
   *
   * 审批只在 turn 进行中存在，不是 transcript item；刷新或切回会话时要靠
   * `approval/list` 补载。它们必须和消息流同一个滚动容器、排在最后，不能做成
   * 页头横幅——横幅会浮在所有历史消息上方，看起来像审批发生在会话开头。
   */
  approvals?: ApprovalView[]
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
  /** 新消息到达且用户停留在底部时自动跟随，默认开启。 */
  autoScroll?: boolean
  /**
   * 会话是否正在运行（服务端 `thread/read.status === "running"`）。
   *
   * 只用于计划状态：`in_progress` 在 turn 结束后要降级成 pending，否则胶囊
   * 永久转圈。必须来自会话运行态而不是消息的 `streaming` 标记——刷新后历史
   * 消息全是 `sent`，那种推导会让计划状态来回抖动。
   */
  running?: boolean
  /** 会话身份；切换会话时强制回到最新消息。 */
  resetKey?: string | null
  /** 顶部悬浮层（路由胶囊）的深度：内容从它下面滚过并淡出。 */
  edgeTop?: number | string
  /** 底部悬浮层（输入区）的深度：同样的淡出，并留出可滚到的空间。 */
  edgeFoot?: number | string
  className?: string
}

interface CurrentPlan {
  items: TodoItemView[]
  explanation?: string
}

/**
 * 会话的当前计划。
 *
 * `update_plan` 一次提交完整列表，同一 turn 的多次调用是整表替换；跨 turn 取
 * 最后一条，计划作为会话级状态持续停在输入框上方。
 *
 * `in_progress` 只代表「此刻正在做」；turn 结束后要降级为 pending，否则胶囊
 * 永久转圈。降级只在渲染点做，不改写消息数据。
 */
function latestPlanOf(
  messages: MessageView[],
  running: boolean,
): CurrentPlan | undefined {
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const parts = messages[index].parts
    if (!parts) {
      continue
    }
    for (let partIndex = parts.length - 1; partIndex >= 0; partIndex -= 1) {
      const part = parts[partIndex]
      if (part.kind === 'todo' && part.items.length > 0) {
        if (running) {
          return { items: part.items, explanation: part.explanation }
        }
        return {
          items: part.items.map((item) =>
            item.status === 'in_progress'
              ? { ...item, status: 'pending' as const }
              : item,
          ),
          explanation: part.explanation,
        }
      }
    }
  }
  return undefined
}

export const SessionThread = memo(function SessionThread({
  messages,
  approvals,
  typing = false,
  typingLabel,
  emptyState,
  onApprove,
  onDeny,
  onRetry,
  autoScroll = true,
  running = false,
  resetKey,
  edgeTop,
  edgeFoot,
  className,
}: SessionThreadProps) {
  const { t } = useI18n()
  const lastUserId = useRef<string | null>(null)
  const { scrollRef, contentRef, follow, snap, release, onScroll, pinned, jump } =
    useStickToBottom({
      resetKey,
      enabled: autoScroll,
    })

  // 回调放进 ref 再包一层稳定引用：父级每次渲染重建闭包时，消息行不会跟着重渲染。
  const actionsRef = useRef<SessionThreadActions>({})
  const nextActions = useMemo<SessionThreadActions>(
    () => ({ onApprove, onDeny, onRetry }),
    [onApprove, onDeny, onRetry],
  )
  if (
    actionsRef.current.onApprove !== nextActions.onApprove ||
    actionsRef.current.onDeny !== nextActions.onDeny ||
    actionsRef.current.onRetry !== nextActions.onRetry
  ) {
    actionsRef.current = nextActions
  }
  const stableActions = useMemo<SessionThreadActions>(
    () => ({
      onApprove: (approval, option, answer) =>
        actionsRef.current.onApprove?.(approval, option, answer),
      onDeny: (approval) => actionsRef.current.onDeny?.(approval),
      onRetry: (message) => actionsRef.current.onRetry?.(message),
    }),
    [],
  )

  const visibleMessages = useMemo(
    () =>
      messages.filter(
        (message) =>
          message.role !== 'assistant' ||
          message.status === 'error' ||
          Boolean(message.content.trim()) ||
          Boolean(message.reasoning?.trim()) ||
          Boolean(message.approval) ||
          // 计划片段不参与行内渲染（会话底部固定一枚），只剩计划的消息
          // 不能因此留下一个空白 turn 的间距。
          Boolean(
            message.parts?.some((part) => part.kind !== 'todo') ||
              message.toolCalls?.length,
          ),
      ),
    [messages],
  )

  const items = useMemo(() => deriveStream(visibleMessages), [visibleMessages])

  const last = visibleMessages[visibleMessages.length - 1]
  const lastTurnEmpty =
    last?.role === 'assistant' &&
    last.status === 'streaming' &&
    !last.content.trim() &&
    !last.reasoning?.trim() &&
    (last.parts?.length ?? 0) === 0
  const showThinking = typing && (!last || lastTurnEmpty)

  const currentPlan = useMemo(
    () => latestPlanOf(messages, running),
    [messages, running],
  )

  // 左侧用户消息导航：每个用户消息一个刻度，预览取该 turn 末尾的助手正文。
  const navItems = useMemo(() => {
    const result: ThreadNavItem[] = []
    for (let index = 0; index < visibleMessages.length; index += 1) {
      const message = visibleMessages[index]
      if (message.role !== 'user') {
        continue
      }
      let reply: string | undefined
      for (let next = index + 1; next < visibleMessages.length; next += 1) {
        const candidate = visibleMessages[next]
        if (candidate.role === 'user') {
          break
        }
        if (candidate.role === 'assistant' && candidate.content.trim()) {
          reply = candidate.content
        }
      }
      result.push({ id: message.id, text: message.content, reply })
    }
    return result
  }, [visibleMessages])

  const [scrollNode, setScrollNode] = useState<HTMLDivElement | null>(null)
  // ref 回调必须是稳定引用：内联箭头函数每次 render 都是新函数，React 会先
  // 以 null 调用旧回调再以节点调用新回调，导致 scrollNode 抖动，导航轨在
  // 这段空窗里拿不到容器。
  const attachScrollRef = useCallback(
    (node: HTMLDivElement | null) => {
      scrollRef(node)
      setScrollNode((current) => (current === node ? current : node))
    },
    [scrollRef],
  )

  const revealNavItem = useCallback(
    (item: ThreadNavItem) => {
      // 先释放贴底，否则下一帧的 follow() 会把滚动拉回最新消息。
      release()
      const target = scrollNode?.querySelector<HTMLElement>(
        `[data-thread-nav-anchor="${CSS.escape(item.id)}"]`,
      )
      if (!scrollNode || !target) {
        return
      }
      // 不用 scrollIntoView：路由栈页面带 transform，浏览器会把滚动作用到
      // 外层视口而不是消息流容器。
      const top =
        target.getBoundingClientRect().top -
        scrollNode.getBoundingClientRect().top +
        scrollNode.scrollTop -
        8
      scrollNode.scrollTop = Math.max(0, top)
    },
    [release, scrollNode],
  )

  // 用户发出新消息时强制贴底，即使刚才正在翻阅历史。
  useLayoutEffect(() => {
    if (!autoScroll) {
      return
    }
    let lastUser: MessageView | undefined
    for (let index = visibleMessages.length - 1; index >= 0; index -= 1) {
      if (visibleMessages[index].role === 'user') {
        lastUser = visibleMessages[index]
        break
      }
    }
    if (lastUser && lastUser.id !== lastUserId.current) {
      lastUserId.current = lastUser.id
      snap()
      return
    }
    follow()
  }, [visibleMessages, autoScroll, follow, snap])

  if (
    visibleMessages.length === 0 &&
    !showThinking &&
    (approvals?.length ?? 0) === 0
  ) {
    return (
      <div className={[styles.empty, className ?? ''].filter(Boolean).join(' ')}>
        {emptyState}
      </div>
    )
  }

  const retryById = (messageId: string) => {
    const message = visibleMessages.find((item) => item.id === messageId)
    if (message) {
      onRetry?.(message)
    }
  }

  return (
    <SessionThreadActionsContext.Provider value={stableActions}>
      {/* 外层是定位容器也是可视区；滚动交给 Transcript 内部。导航轨必须挂在
          滚动容器之外，否则会随内容一起滚走，无法作为固定的左侧索引。 */}
      <div className={styles.viewport}>
        <div className={[styles.list, className ?? ''].filter(Boolean).join(' ')}>
          <Transcript
            items={items}
            scrollRef={attachScrollRef}
            contentRef={contentRef}
            onScroll={onScroll}
            showJump={!pinned}
            onJump={jump}
            onRetry={retryById}
            onApprove={onApprove}
            onDeny={onDeny}
            anchorOf={(item) =>
              item.kind === 'user' || item.kind === 'turn' ? item.id : undefined
            }
            edgeTop={edgeTop}
            edgeFoot={edgeFoot}
            footer={
              showThinking ? (
                <div className="cx-stream cx-thinking-line">
                  <span className="cx-shimmer">
                    {typingLabel ?? t('session.thinking')}
                  </span>
                </div>
              ) : null
            }
          />
          {approvals && approvals.length > 0 ? (
            <div className={styles.approvalStack}>
              {approvals.map((approval) => (
                <ApprovalCard
                  key={approval.id}
                  approval={approval}
                  onApprove={onApprove}
                  onDeny={onDeny}
                />
              ))}
            </div>
          ) : null}
        </div>
        <ThreadNavRail
          items={navItems}
          scrollElement={scrollNode}
          onReveal={revealNavItem}
        />
        {/* 计划固定在消息流与输入框之间：它是会话的当前状态，不随消息滚走，
            也不在历史里重复出现。 */}
        {currentPlan ? (
          <div className={styles.planDock}>
            <TodoPlan
              items={currentPlan.items}
              explanation={currentPlan.explanation}
            />
          </div>
        ) : null}
      </div>
    </SessionThreadActionsContext.Provider>
  )
})
