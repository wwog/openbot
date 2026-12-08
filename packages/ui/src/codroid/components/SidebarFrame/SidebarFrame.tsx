import type { ReactNode } from 'react'
import type { AppPlatform } from '../AppShell/AppShell'
import styles from './SidebarFrame.module.css'

export interface SidebarFrameProps {
  /** 顶部居中标题：当前标签名，标签上不再重复文字。 */
  title?: string
  actions?: ReactNode
  search?: ReactNode
  /** 搜索展开时占满整行；由 SearchField 的展开态通知。 */
  searchExpanded?: boolean
  children: ReactNode
  /** 悬浮在列表底部的导航，通常为 BottomNav。 */
  footer: ReactNode
  platform?: AppPlatform
  className?: string
}

/**
 * 侧栏框架：交通灯拖拽行里居中显示当前标签名，右侧依次是可收缩搜索框与
 * 操作按钮；搜索展开时占满整行，标题与右侧按钮一起淡出。
 */
export function SidebarFrame({
  title,
  actions,
  search,
  searchExpanded = false,
  children,
  footer,
  platform = 'mac',
  className,
}: SidebarFrameProps) {
  return (
    <div
      className={[styles.frame, className ?? ''].filter(Boolean).join(' ')}
      data-platform={platform}
    >
      <header
        className={styles.header}
        data-platform={platform}
        data-search-expanded={searchExpanded ? 'true' : undefined}
      >
        {title ? <span className={styles.title}>{title}</span> : null}
        {search ? <div className={styles.search}>{search}</div> : null}
        {actions ? <div className={styles.actions}>{actions}</div> : null}
      </header>

      <div className={styles.list}>{children}</div>

      {/* 列表滚到底部时向背景渐变，悬浮 tab 栏不会和内容直接相撞。 */}
      <div className={styles.fade} aria-hidden="true" />

      <footer className={styles.footer}>{footer}</footer>
    </div>
  )
}
