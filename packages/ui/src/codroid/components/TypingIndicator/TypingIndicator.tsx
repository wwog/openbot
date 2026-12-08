import { useI18n } from '../../i18n'
import styles from './TypingIndicator.module.css'

export interface TypingIndicatorProps {
  label?: string
  className?: string
}

/** 输入指示器；仅用透明度与位移，尊重减少动态偏好。 */
export function TypingIndicator({ label, className }: TypingIndicatorProps) {
  const { t } = useI18n()
  const labelText = label ?? t('session.typing')
  return (
    <div
      className={[styles.typing, className ?? ''].filter(Boolean).join(' ')}
      role="status"
      aria-live="polite"
    >
      <span className={styles.dots} aria-hidden="true">
        <span className={styles.dot} />
        <span className={styles.dot} />
        <span className={styles.dot} />
      </span>
      <span className={styles.label}>{labelText}</span>
    </div>
  )
}
