import type { ReactNode } from 'react'
import { Glass } from '../base'
import styles from './SettingsGroup.module.css'

export interface SettingsGroupProps {
  label?: string
  children: ReactNode
}

/** iOS 内嵌分组列表：圆角卡片 + 行间发丝分隔。 */
export function SettingsGroup({ label, children }: SettingsGroupProps) {
  return (
    <section className={styles.group}>
      {label ? <div className={styles.label}>{label}</div> : null}
      {/* 设置分组是 iOS 的内嵌列表：整体一张玻璃卡，行间发丝线由 CSS 画。 */}
      <Glass className={styles.card}>{children}</Glass>
    </section>
  )
}
