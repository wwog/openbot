import styles from './RippleLayer.module.css'
import type { RippleSpot } from './useRipple'

export interface RippleLayerProps {
  ripples: RippleSpot[]
  className?: string
}

/**
 * 把 useRipple 产生的波纹铺在父元素上。
 *
 * 波纹自带一层绝对定位的裁剪层：父行现在必须 `overflow: visible`（否则
 * glissé 的分段控件 / 开关抬成透镜时会被削平），如果把波纹直接放在行里，
 * 它会溢出到整页。裁剪层自己 `overflow: hidden` + `border-radius: inherit`，
 * 波纹被裁在行框内，行的溢出仍然放行。
 *
 * 父元素需要 `position: relative`。
 */
export function RippleLayer({ ripples, className }: RippleLayerProps) {
  return (
    <span className={styles.layer} aria-hidden="true">
      {ripples.map((ripple) => (
        <span
          key={ripple.id}
          className={[styles.ripple, className ?? ''].filter(Boolean).join(' ')}
          style={{
            left: ripple.x,
            top: ripple.y,
            width: ripple.size,
            height: ripple.size,
          }}
        />
      ))}
    </span>
  )
}
