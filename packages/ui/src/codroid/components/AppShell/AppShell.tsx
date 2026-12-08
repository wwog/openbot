import type {
  CSSProperties,
  KeyboardEvent as ReactKeyboardEvent,
  ReactNode,
  PointerEvent as ReactPointerEvent,
} from 'react'
import { useRef, useState } from 'react'
import { useI18n } from '../../i18n'
import type { RouteCapsule } from '../RouteStack/RouteStack'
import { RouteStack } from '../RouteStack/RouteStack'
import styles from './AppShell.module.css'

const SIDEBAR_MIN = 280
const SIDEBAR_MAX = 420
const SIDEBAR_DEFAULT = 300
const KEY_STEP = 8
const KEY_STEP_LARGE = 24

function clampWidth(value: number): number {
  return Math.min(SIDEBAR_MAX, Math.max(SIDEBAR_MIN, Math.round(value)))
}

export type AppPlatform = 'mac' | 'win' | 'linux'

export interface AppShellProps {
  /** 左侧栏内容，通常为 SidebarFrame。 */
  sidebar: ReactNode
  /** 主区域内容。 */
  children: ReactNode
  /** 侧栏宽度（受控）。 */
  sidebarWidth: number
  onSidebarWidthChange: (width: number) => void
  /** 右侧推入页；打开时以横向路由栈推入，不再是遮罩浮层。 */
  detail?: ReactNode
  detailOpen?: boolean
  onDetailClose?: () => void
  /** 推入页在顶部胶囊里登记的内容。 */
  detailCapsule?: RouteCapsule
  /** 底层页在顶部胶囊里登记的内容。 */
  baseCapsule?: RouteCapsule
  platform?: AppPlatform
  /**
   * 单列布局：侧栏已经作为路由栈根页放进 children，外壳只保留主区域。
   *
   * 窄窗口下侧栏不再是固定的一列，而是栈根；这里只负责撤掉侧栏与分隔条，
   * 不关心栈里放了什么。
   */
  singleColumn?: boolean
  className?: string
}

/**
 * 应用外壳：侧栏与主区域属于同一个窗口块，共享顶部拖拽区。
 * 中间 4px 分隔条支持指针拖动、方向键、Shift 加速、Home / End 与 Enter 复位。
 */
export function AppShell({
  sidebar,
  children,
  sidebarWidth,
  onSidebarWidthChange,
  detail,
  detailOpen = false,
  onDetailClose,
  detailCapsule,
  baseCapsule,
  platform = 'mac',
  singleColumn = false,
  className,
}: AppShellProps) {
  const { t } = useI18n()
  const dragRef = useRef<{ startX: number; startWidth: number } | null>(null)
  const [dragging, setDragging] = useState(false)
  const width = clampWidth(sidebarWidth)

  const style = {
    '--sidebar-width': `${width}px`,
  } as CSSProperties

  const handlePointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return
    event.preventDefault()
    event.currentTarget.setPointerCapture(event.pointerId)
    dragRef.current = { startX: event.clientX, startWidth: width }
    setDragging(true)
  }

  const handlePointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (!dragRef.current) return
    const delta = event.clientX - dragRef.current.startX
    onSidebarWidthChange(clampWidth(dragRef.current.startWidth + delta))
  }

  const endDrag = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (!dragRef.current) return
    dragRef.current = null
    setDragging(false)
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId)
    }
  }

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const step = event.shiftKey ? KEY_STEP_LARGE : KEY_STEP
    if (event.key === 'ArrowLeft') {
      event.preventDefault()
      onSidebarWidthChange(clampWidth(width - step))
    } else if (event.key === 'ArrowRight') {
      event.preventDefault()
      onSidebarWidthChange(clampWidth(width + step))
    } else if (event.key === 'Home') {
      event.preventDefault()
      onSidebarWidthChange(SIDEBAR_MIN)
    } else if (event.key === 'End') {
      event.preventDefault()
      onSidebarWidthChange(SIDEBAR_MAX)
    } else if (event.key === 'Enter') {
      event.preventDefault()
      onSidebarWidthChange(SIDEBAR_DEFAULT)
    }
  }

  return (
    <div
      className={[styles.shell, className ?? ''].filter(Boolean).join(' ')}
      style={style}
      data-platform={platform}
      data-dragging={dragging ? 'true' : undefined}
    >
      <div className={styles.titlebar} aria-hidden="true" />

      <div
        className={styles.body}
        data-single-column={singleColumn ? 'true' : undefined}
      >
        {singleColumn ? null : (
          <>
            <aside
              className={styles.sidebar}
              aria-label={t('settings.sidebarAriaLabel')}
            >
              {sidebar}
            </aside>

            <div className={styles.dividerWrap}>
              <div
                className={styles.divider}
                role="separator"
                aria-orientation="vertical"
                aria-label={t('settings.resizeSidebar')}
                aria-valuemin={SIDEBAR_MIN}
                aria-valuemax={SIDEBAR_MAX}
                aria-valuenow={width}
                aria-valuetext={t('settings.widthPixels', { width })}
                tabIndex={0}
                onPointerDown={handlePointerDown}
                onPointerMove={handlePointerMove}
                onPointerUp={endDrag}
                onPointerCancel={endDrag}
                onKeyDown={handleKeyDown}
              />
            </div>
          </>
        )}

        <main className={styles.main}>
          {detail && detailOpen ? (
            <RouteStack
              pages={[
                // 不伪造胶囊内容：没登记就没有顶部身份栏。
                { key: 'shell:base', node: children, capsule: baseCapsule },
                { key: 'shell:detail', node: detail, capsule: detailCapsule },
              ]}
              onBack={() => onDetailClose?.()}
            />
          ) : (
            children
          )}
        </main>
      </div>
    </div>
  )
}
