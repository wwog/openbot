import type {
  KeyboardEvent as ReactKeyboardEvent,
  ReactNode,
  PointerEvent as ReactPointerEvent,
} from 'react'
import { ChevronRightIcon, GripIcon } from '../../icons'
import { useI18n } from '../../i18n'
import styles from './SectionHeader.module.css'

export interface SectionHeaderProps {
  title: string
  count?: number
  collapsed?: boolean
  onToggle?: () => void
  /** 拖动把手的指针事件，由 HierarchyList 注入。 */
  onDragStart?: (event: ReactPointerEvent<HTMLButtonElement>) => void
  onDragMove?: (event: ReactPointerEvent<HTMLButtonElement>) => void
  onDragEnd?: (event: ReactPointerEvent<HTMLButtonElement>) => void
  /** Alt + 上下方向键移动分区。 */
  onMove?: (direction: -1 | 1) => void
  dragging?: boolean
  dropTarget?: boolean
  sectionKey?: string
  trailing?: ReactNode
  className?: string
}

/** 侧栏分区标题；同时是拖动排序的把手与折叠开关。 */
export function SectionHeader({
  title,
  count,
  collapsed = false,
  onToggle,
  onDragStart,
  onDragMove,
  onDragEnd,
  onMove,
  dragging = false,
  dropTarget = false,
  sectionKey,
  trailing,
  className,
}: SectionHeaderProps) {
  const { t } = useI18n()

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLButtonElement>) => {
    if (!event.altKey) return
    if (event.key === 'ArrowUp') {
      event.preventDefault()
      onMove?.(-1)
    } else if (event.key === 'ArrowDown') {
      event.preventDefault()
      onMove?.(1)
    }
  }

  return (
    <div
      className={[styles.header, className ?? ''].filter(Boolean).join(' ')}
      data-section-key={sectionKey}
      data-dragging={dragging ? 'true' : undefined}
      data-drop-target={dropTarget ? 'true' : undefined}
    >
      <button
        type="button"
        className={styles.toggle}
        onClick={onToggle}
        aria-expanded={!collapsed}
      >
        <span
          className={styles.chevron}
          data-collapsed={collapsed ? 'true' : undefined}
        >
          <ChevronRightIcon size={12} />
        </span>
        <span className={styles.title}>{title}</span>
        {typeof count === 'number' && count > 0 ? (
          <span className={styles.count}>{count}</span>
        ) : null}
      </button>
      {trailing}
      <button
        type="button"
        className={styles.handle}
        aria-label={t('settings.dragSection', { title })}
        title={t('settings.dragSortHint')}
        onPointerDown={onDragStart}
        onPointerMove={onDragMove}
        onPointerUp={onDragEnd}
        onPointerCancel={onDragEnd}
        onKeyDown={handleKeyDown}
      >
        <GripIcon size={13} />
      </button>
    </div>
  )
}
