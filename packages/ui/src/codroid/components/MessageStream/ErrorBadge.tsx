// 失败标记：红色圆点感叹号。用于用户消息与助手回合末尾的重试入口。

export function ErrorBadge() {
  return (
    <span className="cx-error-badge" aria-hidden="true">
      !
    </span>
  )
}
