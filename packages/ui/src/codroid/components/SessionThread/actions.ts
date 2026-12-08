// 会话线程的交互回调放在 context 里，让 memo 的行组件不必因为父级回调引用
// 变化而整列重渲染；流式期间每秒仍有大量父级更新，这一点很关键。

import { createContext, useContext } from 'react'
import type { ApprovalOptionView, ApprovalView, MessageView } from '../../model'

export interface SessionThreadActions {
  onApprove?: (
    approval: ApprovalView,
    option?: ApprovalOptionView,
    answer?: string,
  ) => void
  onDeny?: (approval: ApprovalView) => void
  onRetry?: (message: MessageView) => void
}

export const SessionThreadActionsContext = createContext<SessionThreadActions>(
  {},
)

export function useSessionThreadActions(): SessionThreadActions {
  return useContext(SessionThreadActionsContext)
}
