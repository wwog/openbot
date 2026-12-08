// 会话计划浮层：Codex 的 `Step n / total` 胶囊 + 悬停展开的清单。
//
// 胶囊里的圆环展示完成度；浮层用 fixed 定位挂在触发点上方，避免被消息流的
// `overflow` 裁掉。数据只来自 `todo_write` 的参数，不读取任何存储。

import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'
import { createPortal } from 'react-dom'
import { useI18n } from '../../i18n'
import type { TodoItemView } from '../../model'
import styles from './SessionThread.module.css'

export interface TodoPlanProps {
  items: TodoItemView[]
  /** 计划写入时的补充说明（Codex 的 plan.explanation）；可省略。 */
  explanation?: string
  className?: string
}

interface PopoverPosition {
  left: number
  top?: number
  bottom?: number
}

const PANEL_WIDTH = 320
const PANEL_GAP = 8

function progressOf(items: TodoItemView[]): {
  done: number
  active: number
  percent: number
} {
  const total = items.length
  const done = items.filter((item) => item.status === 'completed').length
  const inProgress = items.findIndex((item) => item.status === 'in_progress')
  const firstOpen = items.findIndex((item) => item.status !== 'completed')
  const index =
    inProgress >= 0
      ? inProgress
      : firstOpen >= 0
        ? firstOpen
        : Math.max(0, total - 1)
  return {
    done,
    active: index,
    percent: total > 0 ? (done / total) * 100 : 0,
  }
}

function Donut({ percent }: { percent: number }) {
  const radius = 6.25
  const circumference = 2 * Math.PI * radius
  // 初次挂载从 0 扫到目标值，进度更新时继续平滑过渡。
  const [shown, setShown] = useState(0)
  useEffect(() => {
    const frame = requestAnimationFrame(() => setShown(percent))
    return () => cancelAnimationFrame(frame)
  }, [percent])
  return (
    <svg
      className={styles.donut}
      viewBox="0 0 16 16"
      width={16}
      height={16}
      aria-hidden="true"
    >
      <circle
        className={styles.donutTrack}
        cx="8"
        cy="8"
        r={radius}
        fill="none"
        strokeWidth="2"
      />
      <circle
        className={styles.donutValue}
        cx="8"
        cy="8"
        r={radius}
        fill="none"
        strokeWidth="2"
        strokeLinecap="round"
        strokeDasharray={circumference}
        strokeDashoffset={circumference * (1 - shown / 100)}
        transform="rotate(-90 8 8)"
      />
    </svg>
  )
}

function StatusGlyph({ status }: { status: TodoItemView['status'] }) {
  if (status === 'completed') {
    return (
      <span className={styles.todoGlyph} data-status="completed">
        <svg viewBox="0 0 16 16" width={16} height={16} aria-hidden="true">
          <circle cx="8" cy="8" r="6" fill="currentColor" opacity="1" />
          <path
            d="M5.2 8.2 7.1 10l3.7-4"
            fill="none"
            stroke="var(--bg-surface)"
            strokeWidth="1.5"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      </span>
    )
  }
  if (status === 'in_progress') {
    return (
      <span className={styles.todoGlyph} data-status="in_progress">
        <span className={styles.todoSpinner} />
      </span>
    )
  }
  return (
    <span className={styles.todoGlyph} data-status="pending">
      <svg viewBox="0 0 16 16" width={16} height={16} aria-hidden="true">
        <rect
          x="2.5"
          y="2.5"
          width="11"
          height="11"
          rx="3"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.3"
        />
      </svg>
    </span>
  )
}

export function TodoPlan({ items, explanation, className }: TodoPlanProps) {
  const { t } = useI18n()
  const [open, setOpen] = useState(false)
  const [position, setPosition] = useState<PopoverPosition | null>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const panelRef = useRef<HTMLDivElement>(null)
  const closeTimer = useRef<number | null>(null)
  // 悬停打开是临时的；点击后“钉住”，直到再次点击、点击外部或 Esc。
  const pinned = useRef(false)
  const panelId = useId()

  const { done, active, percent } = progressOf(items)
  const total = items.length
  // 主题变量挂在 `.appRoot` 上；portal 到 body 会丢失 --bg-elevated 等令牌，
  // 面板会变成透明。挂回 appRoot 才能同时保留 fixed 定位与主题。
  const portalTarget = triggerRef.current?.closest('.appRoot') ?? document.body

  const clearCloseTimer = () => {
    if (closeTimer.current !== null) {
      window.clearTimeout(closeTimer.current)
      closeTimer.current = null
    }
  }

  const place = useCallback(() => {
    const trigger = triggerRef.current
    if (!trigger) {
      return
    }
    const rect = trigger.getBoundingClientRect()
    const width = Math.min(PANEL_WIDTH, window.innerWidth - 16)
    const left = Math.max(8, Math.min(rect.left, window.innerWidth - width - 8))
    const panelHeight = panelRef.current?.offsetHeight ?? 240
    const above = rect.top - panelHeight - PANEL_GAP
    if (above >= 8) {
      setPosition({ left, bottom: window.innerHeight - rect.top + PANEL_GAP })
    } else {
      setPosition({ left, top: rect.bottom + PANEL_GAP })
    }
  }, [])

  useLayoutEffect(() => {
    if (!open) {
      return
    }
    place()
    const onScroll = () => place()
    window.addEventListener('scroll', onScroll, true)
    window.addEventListener('resize', onScroll)
    return () => {
      window.removeEventListener('scroll', onScroll, true)
      window.removeEventListener('resize', onScroll)
    }
  }, [open, place, items])

  useEffect(() => {
    if (!open) {
      return
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        pinned.current = false
        setOpen(false)
      }
    }
    // 点击浮层与触发点之外的位置关闭；捕获阶段处理，避免被消息行吞掉。
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node | null
      if (
        triggerRef.current?.contains(target) ||
        panelRef.current?.contains(target)
      ) {
        return
      }
      pinned.current = false
      setOpen(false)
    }
    window.addEventListener('keydown', onKey)
    document.addEventListener('pointerdown', onPointerDown, true)
    return () => {
      window.removeEventListener('keydown', onKey)
      document.removeEventListener('pointerdown', onPointerDown, true)
    }
  }, [open])

  useEffect(() => clearCloseTimer, [])

  const scheduleClose = () => {
    if (pinned.current) {
      return
    }
    clearCloseTimer()
    closeTimer.current = window.setTimeout(() => setOpen(false), 160)
  }

  const toggle = () => {
    clearCloseTimer()
    if (!open) {
      pinned.current = true
      setOpen(true)
      return
    }
    if (pinned.current) {
      pinned.current = false
      setOpen(false)
    } else {
      // 悬停已经打开，点击只是把它固定住。
      pinned.current = true
    }
  }

  if (total === 0) {
    return null
  }

  return (
    <span
      className={[styles.todoPlan, className ?? ''].filter(Boolean).join(' ')}
    >
      <button
        ref={triggerRef}
        type="button"
        className={styles.todoTrigger}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        onClick={toggle}
        onMouseEnter={() => {
          clearCloseTimer()
          setOpen(true)
        }}
        onMouseLeave={scheduleClose}
        onFocus={() => setOpen(true)}
        onBlur={(event) => {
          if (!panelRef.current?.contains(event.relatedTarget as Node)) {
            if (!pinned.current) {
              scheduleClose()
            }
          }
        }}
      >
        <Donut percent={percent} />
        <span className={styles.todoProgress}>
          {t('session.planStep', { step: active + 1, total })}
        </span>
      </button>
      {open
        ? createPortal(
            <div
              ref={panelRef}
              id={panelId}
              role="dialog"
              aria-label={t('session.planProgress', { done, total })}
              className={styles.todoPanel}
              style={{
                left: position?.left ?? 0,
                top: position?.top,
                bottom: position?.bottom,
              }}
              onMouseEnter={clearCloseTimer}
              onMouseLeave={scheduleClose}
            >
              <div className={styles.todoPanelScroll}>
                {explanation?.trim() ? (
                  <p className={styles.todoExplanation}>{explanation}</p>
                ) : null}
                {items.map((item) => (
                  <div
                    className={styles.todoRow}
                    data-status={item.status}
                    key={`${item.content}:${item.status}`}
                  >
                    <StatusGlyph status={item.status} />
                    <span className={styles.todoText}>{item.content}</span>
                  </div>
                ))}
              </div>
            </div>,
            portalTarget,
          )
        : null}
    </span>
  )
}
