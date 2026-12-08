import type { CSSProperties, ReactNode } from 'react'
import styles from './StatusPill.module.css'

export type StatusTone =
  | 'neutral'
  | 'accent'
  | 'success'
  | 'warning'
  | 'danger'
  | 'muted'

export interface StatusPillProps {
  label: string
  tone?: StatusTone
  dot?: boolean
  /** 自定义圆点颜色，用于任务/追溯等分类。 */
  dotColor?: string
  className?: string
  children?: ReactNode
}

/** 轻量状态标签：1px 边框 + 小圆点，不抢标题注意力。 */
export function StatusPill({
  label,
  tone = 'neutral',
  dot = true,
  dotColor,
  className,
  children,
}: StatusPillProps) {
  const style = dotColor
    ? ({ '--pill-dot': dotColor } as CSSProperties)
    : undefined

  return (
    <span
      className={[styles.pill, styles[tone], className ?? '']
        .filter(Boolean)
        .join(' ')}
      style={style}
    >
      {dot ? <span className={styles.dot} aria-hidden="true" /> : null}
      <span className={styles.label}>{label}</span>
      {children}
    </span>
  )
}
