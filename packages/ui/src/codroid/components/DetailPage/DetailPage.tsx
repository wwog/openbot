import type { ReactNode } from 'react'
import { useEffect } from 'react'
import { useI18n } from '../../i18n'
import { ChevronLeftIcon, ChevronRightIcon } from '../../icons'
import styles from './DetailPage.module.css'

export interface DetailPageTab {
  id: string
  label: string
}

export interface DetailPageProps {
  title: string
  subtitle?: string
  tabs: DetailPageTab[]
  activeTab: string
  onTabChange: (id: string) => void
  onBack: () => void
  /**
   * 是否自带头部。放进路由栈时传 `false`：标题与返回键都在胶囊里，
   * 这一页只保留分区与内容。
   */
  showHeader?: boolean
  children: ReactNode
  /** 返回箭头方向跟随平台习惯（RTL / 某些系统用右箭头）。 */
  direction?: 'ltr' | 'rtl'
  className?: string
}

/**
 * 路由栈里的详情页：整页推入，没有遮罩、没有圆角卡片。
 *
 * 头部左侧是返回键，标题居中偏左；分区切换沿用分段控件。返回只做一件事：
 * 把栈退回去，具体动画由 RouteStack 负责。
 */
export function DetailPage({
  title,
  subtitle,
  tabs,
  activeTab,
  onTabChange,
  onBack,
  showHeader = true,
  children,
  direction = 'ltr',
  className,
}: DetailPageProps) {
  const { t } = useI18n()
  // 推入页也是键盘可达的：Escape 之外，Backspace 在非输入状态下返回。
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Backspace') return
      const target = event.target as HTMLElement | null
      const tag = target?.tagName?.toLowerCase()
      if (tag === 'input' || tag === 'textarea' || target?.isContentEditable)
        return
      event.preventDefault()
      onBack()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [onBack])

  const BackIcon = direction === 'rtl' ? ChevronRightIcon : ChevronLeftIcon

  return (
    <div className={[styles.page, className ?? ''].filter(Boolean).join(' ')}>
      {showHeader ? (
        <header className={styles.header}>
          <button
            type="button"
            className={styles.back}
            aria-label={t('common.back')}
            title={t('common.back')}
            onClick={onBack}
          >
            <BackIcon size={17} />
          </button>
          <div className={styles.headText}>
            <span className={styles.title}>{title}</span>
            {subtitle ? (
              <span className={styles.subtitle}>{subtitle}</span>
            ) : null}
          </div>
        </header>
      ) : null}

      {/* 只有一个分区时不画分段控件：一个选项的切换器只是噪音。 */}
      {tabs.length > 1 ? (
        <div
          className={styles.tabs}
          role="tablist"
          aria-label={t('project.detailSections')}
        >
          {tabs.map((tab) => {
            const active = tab.id === activeTab
            return (
              <button
                key={tab.id}
                type="button"
                role="tab"
                className={styles.tab}
                data-active={active ? 'true' : undefined}
                aria-selected={active}
                onClick={() => onTabChange(tab.id)}
              >
                {tab.label}
              </button>
            )
          })}
        </div>
      ) : null}

      <div className={styles.body}>{children}</div>
    </div>
  )
}
