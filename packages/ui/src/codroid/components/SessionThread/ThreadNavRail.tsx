// 用户消息导航轨：Codex 桌面端左侧的「多步」导航。
//
// 规范来自 ChatGPT.app 的 webview bundle（AppThreadUserMessageNavigationRail）：
// - 至少 4 条用户消息时才出现；否则完全不渲染；
// - 位置固定在消息列左侧、垂直居中，每条用户消息一个 30×2px 的刻度；
// - 当前视口内的用户消息刻度高亮（aria-current），其余低对比度；
// - 悬停 150ms 后在右侧弹出预览卡：用户文本（1 行）+ 该 turn 的回复摘要；
// - 按下-抬起（未拖动）平滑滚动到该用户消息并短暂高亮气泡；
// - 按住沿轨拖动可以 scrub，经过新刻度时即时跳转。
//
// 手势必须用 window 级监听收尾：pointerdown 会触发组件重渲染，React 合成
// 事件的 pointerup 可能因为节点替换而丢失，导航就永远不动。

import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react'
import { createPortal } from 'react-dom'
import { useI18n } from '../../i18n'
import styles from './ThreadNavRail.module.css'

/** 一条导航项：对应一条用户消息。 */
export interface ThreadNavItem {
  /** 稳定的 item id；同时作为 DOM 锚点 `data-thread-nav-anchor`。 */
  id: string
  /** 用户消息文本。 */
  text: string
  /** 该 turn 的回复摘要；没有回复时省略。 */
  reply?: string
}

export interface ThreadNavRailProps {
  items: ThreadNavItem[]
  /** 滚动容器；用于判断当前可见项与 clamp 浮层。 */
  scrollElement: HTMLElement | null
  /** 跳转到某一项时执行。 */
  onReveal: (item: ThreadNavItem, behavior: ScrollBehavior) => void
  /** 悬停某项时回调；用于按需加载预览（当前数据已内联，保留接口）。 */
  onPreview?: (item: ThreadNavItem) => void
  className?: string
}

const HOVER_DELAY_MS = 150
const MIN_ITEMS = 4
/** 移动超过这个距离才算拖动，避免手抖把点击变成 scrub。 */
const DRAG_SLOP = 4

/** 一次按下的手势状态。 */
interface Gesture {
  pointerId: number
  item: ThreadNavItem
  moved: boolean
  lastItemId: string
  startX: number
  startY: number
}

export function ThreadNavRail({
  items,
  scrollElement,
  onReveal,
  onPreview,
  className,
}: ThreadNavRailProps) {
  const { t } = useI18n()
  const [currentIds, setCurrentIds] = useState<Set<string>>(new Set())
  const [hovered, setHovered] = useState<ThreadNavItem | null>(null)
  const [scrubbing, setScrubbing] = useState(false)
  const listRef = useRef<HTMLDivElement>(null)
  const hoverTimer = useRef<number | null>(null)
  const gestureRef = useRef<Gesture | null>(null)
  const cleanupRef = useRef<(() => void) | null>(null)

  // 当前可见的用户消息：直接比较锚点与滚动容器的几何。
  //
  // 不用 IntersectionObserver：消息流在路由栈里带 transform，IO 的交叉计算
  // 在动画期间不稳定，且导航轨与锚点不在同一个滚动根上。
  useEffect(() => {
    if (!scrollElement || items.length === 0) {
      return
    }
    const measure = () => {
      const rootRect = scrollElement.getBoundingClientRect()
      const next = new Set<string>()
      for (const item of items) {
        const element = scrollElement.querySelector<HTMLElement>(
          `[data-thread-nav-anchor="${CSS.escape(item.id)}"]`,
        )
        if (!element) {
          continue
        }
        const rect = element.getBoundingClientRect()
        if (rect.bottom > rootRect.top && rect.top < rootRect.bottom) {
          next.add(item.id)
        }
      }
      setCurrentIds((current) =>
        current.size === next.size && [...next].every((id) => current.has(id))
          ? current
          : next,
      )
    }
    measure()
    scrollElement.addEventListener('scroll', measure, { passive: true })
    window.addEventListener('resize', measure)
    return () => {
      scrollElement.removeEventListener('scroll', measure)
      window.removeEventListener('resize', measure)
    }
  }, [items, scrollElement])

  const clearHoverTimer = useCallback(() => {
    if (hoverTimer.current !== null) {
      window.clearTimeout(hoverTimer.current)
      hoverTimer.current = null
    }
  }, [])

  useEffect(() => clearHoverTimer, [clearHoverTimer])

  // 卸载时清掉 window 监听，避免回调落到已卸载组件。
  useEffect(
    () => () => {
      cleanupRef.current?.()
      cleanupRef.current = null
    },
    [],
  )

  const itemAtPoint = useCallback(
    (clientX: number, clientY: number): ThreadNavItem | null => {
      const element = document.elementFromPoint(clientX, clientY)
      const button = element?.closest<HTMLElement>('[data-thread-nav-id]')
      const id = button?.dataset.threadNavId
      return items.find((item) => item.id === id) ?? null
    },
    [items],
  )

  const reveal = useCallback(
    (item: ThreadNavItem, behavior: ScrollBehavior) => {
      onReveal(item, behavior)
      // 程序化设置 scrollTop 在动画期间不一定会派发可靠的 scroll 事件；
      // 下一帧主动刷新一次当前可见集合与高亮，避免索引停在旧位置。
      const root = scrollElement
      if (root) {
        requestAnimationFrame(() => {
          root.dispatchEvent(new Event('scroll'))
        })
      }
      // 跳转后短暂高亮气泡；与 Codex 的 1400ms 一致。
      const target = scrollElement?.querySelector<HTMLElement>(
        `[data-thread-nav-anchor="${CSS.escape(item.id)}"]`,
      )
      target?.animate?.(
        [
          { backgroundColor: 'color-mix(in srgb, currentColor 12%, transparent)' },
          {
            backgroundColor: 'color-mix(in srgb, currentColor 12%, transparent)',
            offset: 0.3,
          },
          { backgroundColor: 'transparent' },
        ],
        { duration: 1400, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
      )
    },
    [onReveal, scrollElement],
  )

  const armPreview = useCallback(
    (item: ThreadNavItem) => {
      clearHoverTimer()
      hoverTimer.current = window.setTimeout(() => {
        hoverTimer.current = null
        setHovered(item)
        onPreview?.(item)
      }, HOVER_DELAY_MS)
    },
    [clearHoverTimer, onPreview],
  )

  /** 按下某个刻度：记录手势并挂上 window 级监听。 */
  const beginGesture = useCallback(
    (item: ThreadNavItem, event: React.PointerEvent<HTMLButtonElement>) => {
      if (event.button !== 0) {
        return
      }
      cleanupRef.current?.()
      clearHoverTimer()
      setHovered(null)

      const gesture: Gesture = {
        pointerId: event.pointerId,
        item,
        moved: false,
        lastItemId: item.id,
        startX: event.clientX,
        startY: event.clientY,
      }
      gestureRef.current = gesture

      const onMove = (moveEvent: PointerEvent) => {
        if (moveEvent.pointerId !== gesture.pointerId) {
          return
        }
        const distance = Math.hypot(
          moveEvent.clientX - gesture.startX,
          moveEvent.clientY - gesture.startY,
        )
        if (!gesture.moved && distance < DRAG_SLOP) {
          return
        }
        const target = itemAtPoint(moveEvent.clientX, moveEvent.clientY)
        if (!target) {
          return
        }
        if (!gesture.moved || gesture.lastItemId !== target.id) {
          gesture.moved = true
          gesture.lastItemId = target.id
          setScrubbing(true)
          setHovered(target)
          reveal(target, 'instant')
        }
      }

      const finish = (upEvent: PointerEvent) => {
        if (upEvent.pointerId !== gesture.pointerId) {
          return
        }
        cleanup()
        gestureRef.current = null
        setScrubbing(false)
        if (gesture.moved) {
          // 拖动结束；不要再把抬起位置当成一次点击。
          return
        }
        // 未移动 = 点击：用按下时记住的条目，不依赖抬起位置上的命中测试
        //（拖动过或指针略微移出都会让 elementFromPoint 落空）。
        reveal(gesture.item, 'smooth')
      }

      const cleanup = () => {
        window.removeEventListener('pointermove', onMove, true)
        window.removeEventListener('pointerup', finish, true)
        window.removeEventListener('pointercancel', finish, true)
        cleanupRef.current = null
      }

      window.addEventListener('pointermove', onMove, true)
      window.addEventListener('pointerup', finish, true)
      window.addEventListener('pointercancel', finish, true)
      cleanupRef.current = cleanup
    },
    [clearHoverTimer, itemAtPoint, reveal],
  )

  const groups = useMemo(() => {
    // 超过 64 条的会话按组切分，和 Codex 的虚拟化边界一致；这里只做布局分组。
    const result: ThreadNavItem[][] = []
    for (let index = 0; index < items.length; index += 64) {
      result.push(items.slice(index, index + 64))
    }
    return result
  }, [items])

  const hoveredIndex = hovered
    ? items.findIndex((item) => item.id === hovered.id)
    : -1

  if (items.length < MIN_ITEMS) {
    return null
  }

  return (
    <nav
      className={[styles.rail, className ?? ''].filter(Boolean).join(' ')}
      aria-label={t('session.navAria')}
      data-scrubbing={scrubbing ? 'true' : undefined}
      onPointerLeave={() => {
        clearHoverTimer()
        if (!gestureRef.current) {
          setHovered(null)
        }
      }}
    >
      <div ref={listRef} className={styles.list}>
        {groups.map((group, groupIndex) => (
          <div
            key={group[0]?.id ?? groupIndex}
            className={styles.group}
            style={{ height: group.length * 10 }}
          >
            {group.map((item) => {
              const absoluteIndex = items.indexOf(item)
              const distance =
                hoveredIndex >= 0 ? Math.abs(absoluteIndex - hoveredIndex) : null
              const progress =
                currentIds.has(item.id) || hovered?.id === item.id
                  ? 1
                  : distance !== null && distance <= 3
                    ? [0, 0.7, 0.4, 0.2][distance]
                    : 0.16
              return (
                <button
                  key={item.id}
                  type="button"
                  className={styles.marker}
                  data-thread-nav-id={item.id}
                  data-current={currentIds.has(item.id) ? 'true' : undefined}
                  data-target={hovered?.id === item.id ? 'true' : undefined}
                  aria-current={currentIds.has(item.id) ? 'true' : undefined}
                  aria-label={t('session.navJump', {
                    position: absoluteIndex + 1,
                  })}
                  onPointerDown={(event) => beginGesture(item, event)}
                  onPointerEnter={() => {
                    if (!gestureRef.current) {
                      armPreview(item)
                    }
                  }}
                  onFocus={() => armPreview(item)}
                  onClick={() => {
                    // 跳转已在 pointerup 里完成。这里只接住键盘 / 辅助技术
                    // 触发的 click（它们没有 pointer 序列）。
                    if (!gestureRef.current) {
                      reveal(item, 'smooth')
                    }
                  }}
                  onKeyDown={(event) => {
                    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                      event.preventDefault()
                      const next =
                        items[
                          (absoluteIndex +
                            (event.key === 'ArrowDown' ? 1 : -1) +
                            items.length) %
                            items.length
                        ]
                      listRef.current
                        ?.querySelector<HTMLElement>(
                          `[data-thread-nav-id="${CSS.escape(next.id)}"]`,
                        )
                        ?.focus()
                    }
                  }}
                >
                  <span
                    className={styles.tick}
                    style={{ transform: `scaleX(${0.2308 + 0.7692 * progress})` }}
                  />
                </button>
              )
            })}
          </div>
        ))}
      </div>
      {hovered ? <NavPreview item={hovered} anchor={hovered.id} /> : null}
    </nav>
  )
}

/** 预览卡：锚定在被悬停的刻度右侧，clamp 到视口内。 */
function NavPreview({ item, anchor }: { item: ThreadNavItem; anchor: string }) {
  const { t } = useI18n()
  const panelRef = useRef<HTMLDivElement>(null)
  const [position, setPosition] = useState<{ left: number; top: number } | null>(
    null,
  )

  useLayoutEffect(() => {
    const marker = document.querySelector<HTMLElement>(
      `[data-thread-nav-id="${CSS.escape(anchor)}"]`,
    )
    if (!marker) {
      return
    }
    const rect = marker.getBoundingClientRect()
    const panelWidth = 320
    const panelHeight = panelRef.current?.offsetHeight ?? 120
    const left = Math.min(
      Math.max(12, rect.right + 10),
      window.innerWidth - panelWidth - 12,
    )
    const top = Math.min(
      Math.max(12, rect.top - panelHeight / 2),
      window.innerHeight - panelHeight - 12,
    )
    setPosition({ left, top })
  }, [anchor])

  // 主题变量挂在 `.appRoot`；portal 到 body 会丢 token。
  const portalTarget = panelRef.current?.closest('.appRoot') ?? document.body

  return createPortal(
    <div
      ref={panelRef}
      className={styles.preview}
      role="tooltip"
      style={{
        left: position?.left ?? 0,
        top: position?.top ?? 0,
        visibility: position ? 'visible' : 'hidden',
      }}
    >
      <div className={styles.previewTitle}>
        {item.text.trim() || t('session.navEmpty')}
      </div>
      {item.reply?.trim() ? (
        <div className={styles.previewBody}>{item.reply.trim()}</div>
      ) : null}
    </div>,
    portalTarget,
  )
}
