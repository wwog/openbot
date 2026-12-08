import type { CSSProperties } from 'react'
import { t } from '../../i18n'
import type { ConnectionState, PresenceStatus } from '../../model'
import styles from './StatusDot.module.css'

export interface StatusDotProps {
  status: PresenceStatus | ConnectionState
  /** 像素直径，默认 8。 */
  size?: number
  /** 提供给屏幕阅读器的说明；留空则视为装饰。 */
  label?: string
  pulse?: boolean
  className?: string
}

// 仅保留键名；文案在调用时按当前语言取。
const LABEL_KEYS = {
  online: 'session.statusOnline',
  away: 'session.statusAway',
  busy: 'session.statusBusy',
  offline: 'session.statusOffline',
  connecting: 'session.statusConnecting',
  error: 'session.statusError',
} as const

/** 状态的本地化文案，供列表与连接卡片复用。 */
export function statusLabel(status: PresenceStatus | ConnectionState): string {
  return t(LABEL_KEYS[status])
}

function toneOf(status: PresenceStatus | ConnectionState): string {
  if (status === 'online') return 'online'
  if (status === 'away' || status === 'busy' || status === 'connecting') {
    return 'busy'
  }
  if (status === 'error') return 'error'
  return 'offline'
}

/** 状态点；只表达状态，不使用阴影或发光。 */
export function StatusDot({
  status,
  size = 8,
  label,
  pulse = false,
  className,
}: StatusDotProps) {
  const style = {
    '--dot-size': `${size}px`,
  } as CSSProperties

  return (
    <span
      className={[styles.dot, className ?? ''].filter(Boolean).join(' ')}
      data-tone={toneOf(status)}
      data-pulse={pulse ? 'true' : undefined}
      style={style}
      role={label ? 'img' : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
    />
  )
}
