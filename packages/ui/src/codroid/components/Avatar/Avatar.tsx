import type { CSSProperties } from 'react'
import { useState } from 'react'
import type { AvatarEyeStyle } from '../../model'
import styles from './Avatar.module.css'

/**
 * 由 id 稳定派生一个 32 位哈希（FNV-1a + 终混）。
 *
 * 普通的累加哈希会让相邻 id 得到相邻的色相/形状，看起来像按顺序轮转；
 * 终混把低位打散，同一批机器人才会真正显得随机。
 */
function hashOf(id: string): number {
  let hash = 2166136261
  for (let index = 0; index < id.length; index += 1) {
    hash ^= id.charCodeAt(index)
    hash = Math.imul(hash, 16777619)
  }
  hash ^= hash >>> 16
  hash = Math.imul(hash, 2246822507)
  hash ^= hash >>> 13
  hash = Math.imul(hash, 3266489909)
  hash ^= hash >>> 16
  return hash >>> 0
}

/**
 * 20 种圆角矩形：四角半径各自随机，但不是正圆也不是随意 blob，
 * 整体仍是圆润的矩形。半径以头像边长的比例表示。
 */
const SHAPES: ReadonlyArray<readonly [number, number, number, number]> = [
  [0.34, 0.34, 0.34, 0.34],
  [0.5, 0.24, 0.5, 0.24],
  [0.24, 0.5, 0.24, 0.5],
  [0.5, 0.5, 0.24, 0.24],
  [0.24, 0.24, 0.5, 0.5],
  [0.46, 0.46, 0.46, 0.2],
  [0.2, 0.46, 0.46, 0.46],
  [0.46, 0.2, 0.46, 0.2],
  [0.2, 0.46, 0.2, 0.46],
  [0.5, 0.3, 0.24, 0.44],
  [0.3, 0.5, 0.44, 0.24],
  [0.44, 0.24, 0.5, 0.3],
  [0.24, 0.44, 0.3, 0.5],
  [0.5, 0.5, 0.5, 0.5],
  [0.42, 0.22, 0.38, 0.26],
  [0.22, 0.42, 0.26, 0.38],
  [0.38, 0.26, 0.42, 0.22],
  [0.26, 0.38, 0.22, 0.42],
  [0.3, 0.5, 0.3, 0.5],
  [0.5, 0.3, 0.5, 0.3],
]

/** 可选形状数量；供头像编辑器枚举。 */
export const AVATAR_SHAPE_COUNT = SHAPES.length

export interface AvatarProps {
  id: string
  name: string
  /** 提供时直接显示图片，不再绘制默认的表情块。 */
  imageUrl?: string
  /** 选择的 emoji；没有图片时代替默认的眨眼方块。 */
  emoji?: string
  /** 显式指定底色；省略时按 id 派生。 */
  color?: string
  /** 显式形状索引（0–19）；省略时按 id 派生，保证同一 id 不会换脸。 */
  shape?: number
  /** 眼睛样式；省略时单眼。 */
  eye?: AvatarEyeStyle
  /** 像素尺寸，默认 32。 */
  size?: number
  /** 任务执行中：眼睛持续快速眨动。 */
  running?: boolean
  /**
   * 静置时也偶尔眨眼。用于会话胶囊这类需要“活着”的位置；
   * 列表里默认关闭，避免整屏头像一起动。
   */
  idleBlink?: boolean
  className?: string
}

/**
 * 头像：图片、选择的 emoji，或按 id 派生的圆角色块，中间一只圆角矩形的眼睛。
 *
 * - 形状与颜色都由 id 稳定派生，同一机器人不会每次刷新换脸。
 * - 点击头像立刻眨一次。
 * - `running` 表示任务执行中，眨眼更频繁；`idleBlink` 表示静置时也偶尔眨。
 */
export function Avatar({
  id,
  imageUrl,
  emoji,
  color,
  shape,
  eye = 'single',
  size = 32,
  running = false,
  idleBlink = false,
  className,
}: AvatarProps) {
  const [blinkKey, setBlinkKey] = useState(0)
  const hash = hashOf(id)

  const blink = () => {
    setBlinkKey((current) => current + 1)
  }

  // 每个头像的眨眼相位错开，避免同一屏里所有眼睛同步闪。
  const delaySeconds = ((hash >>> 16) % 4000) / 1000

  const shapeIndex =
    shape !== undefined
      ? Math.abs(Math.trunc(shape)) % SHAPES.length
      : (hash >>> 8) % SHAPES.length
  const radii = SHAPES[shapeIndex]
  const style = {
    '--avatar-size': `${size}px`,
    '--avatar-hue': `${(hash >>> 4) % 360}`,
    '--avatar-delay': `${delaySeconds.toFixed(2)}s`,
    '--avatar-r-tl': `${(radii[0] * size).toFixed(2)}px`,
    '--avatar-r-tr': `${(radii[1] * size).toFixed(2)}px`,
    '--avatar-r-br': `${(radii[2] * size).toFixed(2)}px`,
    '--avatar-r-bl': `${(radii[3] * size).toFixed(2)}px`,
    ...(color ? { '--avatar-color': color } : null),
  } as CSSProperties

  // 双眼样式画两只；细眼是一条横线，不画瞳孔。
  const eyeSides = eye === 'double' ? ['left', 'right'] : ['single']
  const eyes = eyeSides.map((side) => (
    <span key={side} className={styles.eye}>
      {eye === 'squint' ? null : <span className={styles.pupil} />}
    </span>
  ))

  return (
    <span
      // 点击时重放眨眼动画：key 变化会让 CSS 动画重新开始。
      className={[styles.avatar, className ?? ''].filter(Boolean).join(' ')}
      style={style}
      data-avatar={id}
      data-running={running ? 'true' : undefined}
      data-idle={idleBlink ? 'true' : undefined}
      onClick={blink}
      aria-hidden="true"
    >
      {imageUrl ? (
        <img className={styles.image} src={imageUrl} alt="" draggable={false} />
      ) : emoji ? (
        <span className={styles.emoji} aria-hidden="true">
          {emoji}
        </span>
      ) : (
        <span key={blinkKey} className={styles.face} aria-hidden="true">
          <span className={styles.eyes} data-eye={eye}>
            {eyes}
          </span>
        </span>
      )}
    </span>
  )
}
