import type { ReactNode } from 'react'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import styles from './FadeSwitch.module.css'

/** 与 CSS 中的过渡 / 动画时长保持一致。 */
const OUT_MS = 110
const IN_MS = 180

type EnterPhase = 'idle' | 'in'

export interface FadeSwitchProps {
  /** 切换键；变化时旧内容先淡出，落定后再换上新内容淡入。 */
  switchKey: string
  children: ReactNode
  className?: string
}

/**
 * 标签内容的标准淡出淡入。
 *
 * - 键变化的那次渲染仍输出旧内容，并在同一帧开始淡出，不会先闪一下新内容。
 * - 淡出结束才换内容，两份画面不会同时留在 DOM 里。
 * - 淡出阶段内容不可交互，避免点到正在消失的行。
 */
export function FadeSwitch({
  switchKey,
  children,
  className,
}: FadeSwitchProps) {
  const [shownKey, setShownKey] = useState(switchKey)
  const [enterPhase, setEnterPhase] = useState<EnterPhase>('idle')
  /** 上一次真正上屏的内容；淡出阶段用它保持旧画面。 */
  const liveRef = useRef<ReactNode>(children)
  const swapTimer = useRef<number | null>(null)
  const settleTimer = useRef<number | null>(null)

  const stale = shownKey !== switchKey
  const phase = stale ? 'out' : enterPhase

  // 未在切换时实时镜像内容；键变化后的那次渲染拿到的是切换前的快照。
  useLayoutEffect(() => {
    if (!stale) {
      liveRef.current = children
    }
  })

  // 淡出结束再换内容；期间键再变化就重新计时，直接落到最新的标签。
  // 若在淡出途中又切回原标签，取消换页，让旧内容淡回原样。
  useLayoutEffect(() => {
    if (swapTimer.current !== null) {
      window.clearTimeout(swapTimer.current)
      swapTimer.current = null
    }
    if (!stale) {
      return
    }
    swapTimer.current = window.setTimeout(() => {
      swapTimer.current = null
      setShownKey(switchKey)
      setEnterPhase('in')
      if (settleTimer.current !== null) {
        window.clearTimeout(settleTimer.current)
      }
      settleTimer.current = window.setTimeout(() => {
        settleTimer.current = null
        setEnterPhase('idle')
      }, IN_MS)
    }, OUT_MS)
  }, [stale, switchKey])

  useEffect(
    () => () => {
      if (swapTimer.current !== null) window.clearTimeout(swapTimer.current)
      if (settleTimer.current !== null) {
        window.clearTimeout(settleTimer.current)
      }
    },
    [],
  )

  return (
    <div
      className={[styles.root, className ?? ''].filter(Boolean).join(' ')}
      data-phase={phase}
      inert={stale ? true : undefined}
    >
      {stale ? liveRef.current : children}
    </div>
  )
}
