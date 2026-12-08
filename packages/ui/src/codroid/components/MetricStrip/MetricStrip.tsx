import type { CSSProperties, ReactNode } from 'react'
import styles from './MetricStrip.module.css'

export interface MetricStripItem {
  label: string
  value: ReactNode
  /** 数值下方的补充说明；没有就不占位。 */
  hint?: string
}

export interface MetricStripProps {
  items: MetricStripItem[]
  className?: string
}

/**
 * 一行数字摘要。
 *
 * 不是仪表盘卡片：没有独立底色、没有阴影，只用发丝线和留白分组。数字使用
 * 等宽数字，避免流式更新时宽度跳动。
 */
export function MetricStrip({ items, className }: MetricStripProps) {
  return (
    <dl className={[styles.strip, className ?? ''].filter(Boolean).join(' ')}>
      {items.map((item, index) => (
        <div
          key={item.label}
          className={styles.item}
          style={{ '--i': index } as CSSProperties}
        >
          <dt className={styles.label}>{item.label}</dt>
          <dd className={styles.value}>{item.value}</dd>
          {item.hint ? <dd className={styles.hint}>{item.hint}</dd> : null}
        </div>
      ))}
    </dl>
  )
}
