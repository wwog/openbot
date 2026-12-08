import type { PointerEvent as ReactPointerEvent } from 'react'
import { useCallback, useRef, useState } from 'react'

export interface RippleSpot {
  id: number
  x: number
  y: number
  size: number
}

const RIPPLE_LIFETIME_MS = 600

/**
 * 指针位置扩散的水波纹。
 *
 * 返回当前波纹列表与触发函数；调用方在 `pointerdown` 时把事件传进来，
 * 并把波纹渲染为绝对定位的圆（父元素需要 overflow: hidden）。
 */
export function useRipple() {
  const [ripples, setRipples] = useState<RippleSpot[]>([])
  const seed = useRef(0)

  const spawnRipple = useCallback((event: ReactPointerEvent<HTMLElement>) => {
    const rect = event.currentTarget.getBoundingClientRect()
    const size = Math.max(rect.width, rect.height) * 1.9
    const ripple: RippleSpot = {
      id: seed.current++,
      x: event.clientX - rect.left - size / 2,
      y: event.clientY - rect.top - size / 2,
      size,
    }
    setRipples((current) => [...current, ripple])
    window.setTimeout(() => {
      setRipples((current) => current.filter((item) => item.id !== ripple.id))
    }, RIPPLE_LIFETIME_MS)
  }, [])

  return { ripples, spawnRipple }
}
