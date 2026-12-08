import { useI18n } from '../../i18n'
import type { UsageView } from '../../model'
import { formatTokens } from '../../utils/format'
import styles from './UsageMeter.module.css'

export interface UsageMeterProps {
  usage: UsageView
  className?: string
}

export function usageTotal(usage: UsageView): number {
  return usage.inputTokens + usage.outputTokens
}

/**
 * Token 用量条。
 *
 * 输入 / 输出构成总量；缓存命中与推理是这两个桶的子集，只在图例里标注，
 * 不再叠进条形，避免把同一次用量算两遍。
 */
export function UsageMeter({ usage, className }: UsageMeterProps) {
  const { t } = useI18n()
  const total = usageTotal(usage)
  const inputShare = total > 0 ? usage.inputTokens / total : 0
  const outputShare = total > 0 ? usage.outputTokens / total : 0
  const empty = total === 0

  return (
    <div className={[styles.meter, className ?? ''].filter(Boolean).join(' ')}>
      <div
        className={styles.track}
        role="img"
        data-empty={empty ? 'true' : undefined}
        aria-label={
          empty
            ? t('session.noTokenUsage')
            : t('session.usageAria', {
                input: usage.inputTokens,
                output: usage.outputTokens,
              })
        }
      >
        {empty ? null : (
          <>
            <span
              className={styles.input}
              style={{ width: `${inputShare * 100}%` }}
            />
            <span
              className={styles.output}
              style={{ width: `${outputShare * 100}%` }}
            />
          </>
        )}
      </div>

      <dl className={styles.legend}>
        <div className={styles.entry} data-tone="input">
          <dt>
            <span className={styles.swatch} />
            {t('common.input')}
          </dt>
          <dd>{formatTokens(usage.inputTokens)}</dd>
        </div>
        <div className={styles.entry} data-tone="output">
          <dt>
            <span className={styles.swatch} />
            {t('common.output')}
          </dt>
          <dd>{formatTokens(usage.outputTokens)}</dd>
        </div>
        <div className={styles.entry} data-tone="muted">
          <dt>{t('session.cacheHit')}</dt>
          <dd>{formatTokens(usage.cachedInputTokens)}</dd>
        </div>
        <div className={styles.entry} data-tone="muted">
          <dt>{t('session.reasoning')}</dt>
          <dd>{formatTokens(usage.reasoningTokens)}</dd>
        </div>
      </dl>

      {empty ? (
        <p className={styles.empty}>{t('session.noUsageHint')}</p>
      ) : null}
    </div>
  )
}
