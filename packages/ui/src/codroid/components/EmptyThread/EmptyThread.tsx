import type { ReactNode } from 'react'
import { useI18n } from '../../i18n'
import { SparkIcon } from '../../icons'
import styles from './EmptyThread.module.css'

export interface EmptyThreadProps {
  title?: string
  description?: string
  suggestions?: string[]
  onSuggestion?: (suggestion: string) => void
  icon?: ReactNode
  className?: string
}

/** 空会话：品牌符号 + 一段克制的引导 + 可选建议。 */
export function EmptyThread({
  title,
  description,
  suggestions,
  onSuggestion,
  icon,
  className,
}: EmptyThreadProps) {
  const { t } = useI18n()
  const titleText = title ?? t('session.startSession')
  const descriptionText = description ?? t('session.startSessionHint')
  const suggestionList = suggestions ?? [
    t('session.suggestionStructure'),
    t('session.suggestionFailedTasks'),
    t('session.suggestionStorybook'),
  ]
  return (
    <div className={[styles.empty, className ?? ''].filter(Boolean).join(' ')}>
      <span className={styles.mark} aria-hidden="true">
        {icon ?? <SparkIcon size={20} />}
      </span>
      <h2 className={styles.title}>{titleText}</h2>
      <p className={styles.description}>{descriptionText}</p>
      {suggestionList.length > 0 ? (
        <div className={styles.suggestions}>
          {suggestionList.map((suggestion) =>
            onSuggestion ? (
              <button
                key={suggestion}
                type="button"
                className={styles.chip}
                onClick={() => onSuggestion(suggestion)}
              >
                {suggestion}
              </button>
            ) : (
              <span key={suggestion} className={styles.chip}>
                {suggestion}
              </span>
            ),
          )}
        </div>
      ) : null}
    </div>
  )
}
