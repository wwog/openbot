// 右键菜单：受控浮层，视觉对齐 glissé 的菜单卡片。
//
// glissé 的 ContextMenu 是「包裹区域 + 自己监听右键」的形态，而侧栏需要
// 「宿主给坐标 + items」的受控浮层。这里保留受控 API，卡片用 glissé 的
// --lg-* 玻璃令牌手画（底色 + 内描边 + 外投影），条目交互（悬停底衬滑动、
// 危险项红色、分隔线、键盘导航）与组件库一致。
//
// 为什么不用 <Glass>：它会给元素挂上 `--lg-filter: url(#glisse-backdrop-N)`
// 的 SVG 折射滤镜；portal 到别处的节点解析不到那个 SVG 定义，Chromium 会把
// 整块绘制丢弃——元素在 DOM、能命中指针，却一个像素都不画。
//
// 键盘：上下键移动、Enter 触发、Escape / 点击外部 / 滚动关闭；
// 关闭后焦点回到打开前的元素。

import type { ReactNode } from 'react'
import {
  Fragment,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'
import { createPortal } from 'react-dom'
import { useI18n } from '../../i18n'
import styles from './ContextMenu.module.css'

export interface ContextMenuItem {
  id: string
  label: string
  /** 左侧图标；与 label 同一行，不参与命中区域。 */
  icon?: ReactNode
  /** 右侧快捷键提示，例如 ⌘C。 */
  shortcut?: string
  /** 危险动作用红色。 */
  tone?: 'default' | 'danger'
  disabled?: boolean
  /** 在这一项之前画分隔线；危险项默认自动分隔。 */
  separatorBefore?: boolean
  onSelect: () => void
}

export interface ContextMenuProps {
  /** 锚点坐标（视口坐标）；`null` 表示关闭。 */
  position: { x: number; y: number } | null
  items: ContextMenuItem[]
  onClose: () => void
  /** 可选标题，通常是右键的那一项的名字。 */
  title?: ReactNode
  className?: string
}

/** 菜单边缘到视口的最小距离。 */
const EDGE = 8

function separated(items: ContextMenuItem[], index: number): boolean {
  if (index === 0) return false
  const item = items[index]
  const previous = items[index - 1]
  return (
    (item.tone === 'danger' && previous?.tone !== 'danger') ||
    Boolean(item.separatorBefore)
  )
}

export function ContextMenu({
  position,
  items,
  onClose,
  title,
  className,
}: ContextMenuProps) {
  const { t } = useI18n()
  const cardRef = useRef<HTMLDivElement>(null)
  const plateRef = useRef<HTMLSpanElement>(null)
  const [placed, setPlaced] = useState<{
    left: number
    top: number
    back: boolean
    up: boolean
  } | null>(null)
  const [active, setActive] = useState(-1)
  const beforeRef = useRef<Element | null>(null)
  /** 打开时刻：右键自身会先派发一次指针事件，头几帧不能被它关掉。 */
  const openedAt = useRef(0)

  const enabled = items
    .map((item, index) => (item.disabled ? -1 : index))
    .filter((index) => index >= 0)

  useEffect(() => {
    if (!position) return
    beforeRef.current = document.activeElement
    openedAt.current = performance.now()
    setActive(-1)
  }, [position])

  // 定位：以指针为锚，放不下时向另一侧翻。
  useLayoutEffect(() => {
    if (!position) {
      setPlaced(null)
      return
    }
    const card = cardRef.current
    if (!card) return
    const rect = card.getBoundingClientRect()
    const vw = window.innerWidth
    const vh = window.innerHeight
    const back =
      position.x + rect.width > vw - EDGE && position.x - rect.width >= EDGE
    const up =
      position.y + rect.height > vh - EDGE && position.y - rect.height >= EDGE
    setPlaced({
      left: Math.max(
        EDGE,
        Math.min(
          back ? position.x - rect.width : position.x,
          vw - EDGE - rect.width,
        ),
      ),
      top: Math.max(
        EDGE,
        Math.min(
          up ? position.y - rect.height : position.y,
          vh - EDGE - rect.height,
        ),
      ),
      back,
      up,
    })
  }, [position, items.length])

  // 关闭与键盘导航。
  useEffect(() => {
    if (!position) return
    const onPointerDown = (event: PointerEvent) => {
      if (cardRef.current?.contains(event.target as Node)) return
      if (performance.now() - openedAt.current < 250) return
      onClose()
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        onClose()
        return
      }
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault()
        if (enabled.length === 0) return
        setActive((current) => {
          const at = enabled.indexOf(current)
          if (at === -1) {
            return event.key === 'ArrowDown'
              ? enabled[0]
              : enabled[enabled.length - 1]
          }
          const step = event.key === 'ArrowDown' ? 1 : -1
          return enabled[(at + step + enabled.length) % enabled.length]
        })
        return
      }
      if (event.key === 'Enter') {
        const item = items[active]
        if (item && !item.disabled) {
          event.preventDefault()
          onClose()
          item.onSelect()
        }
      }
    }
    window.addEventListener('pointerdown', onPointerDown, true)
    window.addEventListener('keydown', onKey)
    window.addEventListener('resize', onClose)
    window.addEventListener('scroll', onClose, true)
    return () => {
      window.removeEventListener('pointerdown', onPointerDown, true)
      window.removeEventListener('keydown', onKey)
      window.removeEventListener('resize', onClose)
      window.removeEventListener('scroll', onClose, true)
    }
  }, [position, onClose, active, items, enabled])

  // 关闭后把焦点还给打开它的元素。
  useEffect(() => {
    if (position) return
    const before = beforeRef.current
    if (before instanceof HTMLElement && before.isConnected) {
      before.focus({ preventScroll: true })
    }
    beforeRef.current = null
  }, [position])

  // 行高亮：悬停时把底衬滑到该行（与 glissé 菜单的 plate 一致）。
  const highlight = useCallback((index: number) => {
    const card = cardRef.current
    const plate = plateRef.current
    if (!card || !plate) return
    const row = card.querySelector<HTMLElement>(`[data-menu-index="${index}"]`)
    if (!row) return
    const cardRect = card.getBoundingClientRect()
    const rowRect = row.getBoundingClientRect()
    plate.style.transform = `translate(${rowRect.left - cardRect.left}px, ${
      rowRect.top - cardRect.top
    }px)`
    plate.style.width = `${rowRect.width}px`
    plate.style.height = `${rowRect.height}px`
    plate.style.opacity = '1'
    setActive(index)
  }, [])

  const clearHighlight = useCallback(() => {
    const plate = plateRef.current
    if (plate) plate.style.opacity = '0'
    setActive(-1)
  }, [])

  if (!position) {
    return null
  }
  if (typeof document === 'undefined') return null

  // 挂到 body：.appRoot 是 overflow:hidden，fixed 子元素会被裁到它的盒子里
  // （hit-test 能命中，但像素被裁掉——很难排查）。
  // 代价是拿不到 .appRoot 上的主题令牌，所以把需要的几个显式复制到卡片的
  // 内联样式上（下方 style）。这里也不用 glissé 的 <Glass>：它会引用
  // --lg-filter: url(#…)，portal 出去的节点解析不到那个 SVG，整块不绘制。
  if (typeof document === 'undefined') return null
  const root = document.body
  const appRoot =
    document.querySelector<HTMLElement>('.appRoot') ?? document.documentElement
  const theme = appRoot.dataset.theme ?? 'dark'

  return createPortal(
    <div
      ref={cardRef}
      className={['cx-ctx-menu', styles.card, className]
        .filter(Boolean)
        .join(' ')}
      role="menu"
      aria-label={t('settings.actionsMenu')}
      data-theme={theme}
      style={{
        left: placed?.left ?? position.x,
        top: placed?.top ?? position.y,
        visibility: placed ? 'visible' : 'hidden',
        transformOrigin: `${placed?.back ? '100%' : '0'} ${
          placed?.up ? '100%' : '0'
        }`,
      }}
      onPointerLeave={clearHighlight}
    >
      <span ref={plateRef} className={styles.plate} aria-hidden="true" />
      {title ? <div className={styles.title}>{title}</div> : null}
      {items.map((item, index) => (
        <Fragment key={item.id}>
          {separated(items, index) ? (
            <div role="separator" className={styles.separator} />
          ) : null}
          <button
            type="button"
            role="menuitem"
            className={styles.item}
            data-menu-index={index}
            data-destructive={item.tone === 'danger' ? '' : undefined}
            data-active={active === index ? '' : undefined}
            disabled={item.disabled}
            onPointerEnter={() => {
              if (!item.disabled) highlight(index)
            }}
            onClick={() => {
              onClose()
              item.onSelect()
            }}
          >
            {item.icon ? (
              <span className={styles.icon} aria-hidden="true">
                {item.icon}
              </span>
            ) : null}
            <span className={styles.label}>{item.label}</span>
            {item.shortcut ? (
              <span className={styles.shortcut}>{item.shortcut}</span>
            ) : null}
          </button>
        </Fragment>
      ))}
    </div>,
    root,
  )
}
