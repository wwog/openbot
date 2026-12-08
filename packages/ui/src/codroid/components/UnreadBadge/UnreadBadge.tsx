import { useI18n } from '../../i18n'
import styles from './UnreadBadge.module.css'

export interface UnreadBadgeProps {
  count: number
  /** 超过该值显示为 99+，默认 99。 */
  max?: number
  variant?: 'accent' | 'muted'
  className?: string
}

/** 未读计数；0 时不渲染，避免在列表中制造噪音。 */
export function UnreadBadge({
  count,
  max = 99,
  variant = 'accent',
  className,
}: UnreadBadgeProps) {
  const { tn } = useI18n()
  if (!count || count <= 0) return null
  const text = count > max ? `${max}+` : String(count)

  return (
    <span
      className={[
        styles.badge,
        variant === 'muted' ? styles.muted : '',
        className ?? '',
      ]
        .filter(Boolean)
        .join(' ')}
      aria-label={tn('common.unread', count)}
    >
      {text}
    </span>
  )
}
