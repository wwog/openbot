import type { ReactNode } from 'react'
import styles from './SettingsPage.module.css'

export interface SettingsPageProps {
  title: string
  subtitle?: string
  /** 标题右侧的操作；操作区自动 no-drag，顶部其余区域仍可拖动窗口。 */
  actions?: ReactNode
  children: ReactNode
  className?: string
}

/** 设置主页：可滚动主区域，最大宽度 680，标题 22px。 */
export function SettingsPage({
  title,
  subtitle,
  actions,
  children,
  className,
}: SettingsPageProps) {
  return (
    <div className={[styles.page, className ?? ''].filter(Boolean).join(' ')}>
      <div className={styles.inner}>
        <header className={styles.header}>
          <div className={styles.headerText}>
            <h1 className={styles.title}>{title}</h1>
            {subtitle ? <p className={styles.subtitle}>{subtitle}</p> : null}
          </div>
          {actions ? <div className={styles.actions}>{actions}</div> : null}
        </header>
        <div className={styles.content}>{children}</div>
      </div>
    </div>
  )
}
