import type { CSSProperties } from 'react'
import { LockIcon, WrenchIcon } from '../../icons'
import { useI18n } from '../../i18n'
import type { ToolInfoView } from '../../model'
import { EmptyState } from '../EmptyState/EmptyState'
import { Switch } from '../Switch/Switch'
import styles from './ToolList.module.css'

export interface ToolListProps {
  tools: ToolInfoView[]
  loading?: boolean
  /** 受约束的工具不显示开关，只说明原因。 */
  onToggle?: (name: string, enabled: boolean) => void
  emptyTitle?: string
  emptyDescription?: string
  className?: string
}

/**
 * 工具目录：生效中的工具在前，显式禁用的其次，受用途 / 父会话限制的排最后。
 *
 * 开关只改策略层；受限工具没有开关，因为打开也不会进入下一轮的 ToolSet。
 */
export function ToolList({
  tools,
  loading = false,
  onToggle,
  emptyTitle,
  emptyDescription,
  className,
}: ToolListProps) {
  const { t, tn } = useI18n()
  const emptyTitleText = emptyTitle ?? t('session.noToolsTitle')
  const emptyDescriptionText =
    emptyDescription ?? t('session.noToolsRegisteredDefault')
  if (loading && tools.length === 0) {
    return (
      <div
        className={[styles.list, className ?? ''].filter(Boolean).join(' ')}
        aria-busy="true"
      >
        {['first', 'second', 'third', 'fourth', 'fifth'].map((key, index) => (
          <div
            key={key}
            className={styles.skeleton}
            style={{ '--i': index } as CSSProperties}
          >
            <span className={styles.skeletonIcon} />
            <span className={styles.skeletonText} />
            <span className={styles.skeletonSwitch} />
          </div>
        ))}
      </div>
    )
  }

  if (tools.length === 0) {
    return (
      <EmptyState
        compact
        title={emptyTitleText}
        description={emptyDescriptionText}
      />
    )
  }

  return (
    <div className={[styles.list, className ?? ''].filter(Boolean).join(' ')}>
      {tools.map((tool, index) => (
        <div
          key={tool.name}
          className={styles.row}
          data-enabled={tool.enabled ? 'true' : undefined}
          data-restricted={tool.restricted ? 'true' : undefined}
          style={{ '--i': index } as CSSProperties}
        >
          <span className={styles.icon} aria-hidden="true">
            <WrenchIcon size={14} />
          </span>

          <div className={styles.text}>
            <div className={styles.titleRow}>
              <span className={styles.name}>{tool.name}</span>
              {tool.readOnly ? (
                <span className={styles.badge}>{t('session.readOnly')}</span>
              ) : null}
              {tool.calls > 0 ? (
                <span className={styles.calls}>
                  {tn('session.toolCalls', tool.calls)}
                </span>
              ) : null}
            </div>
            <p className={styles.description}>
              {tool.description || t('session.noDescription')}
            </p>
          </div>

          {tool.restricted ? (
            <span
              className={styles.locked}
              title={t('session.toolRestrictedHint')}
            >
              <LockIcon size={11} />
              {t('session.unavailable')}
            </span>
          ) : onToggle ? (
            <Switch
              checked={tool.enabled}
              onChange={(checked) => onToggle(tool.name, checked)}
              label={t(
                tool.enabled
                  ? 'session.toolEnabledAria'
                  : 'session.toolDisabledAria',
                { name: tool.name },
              )}
            />
          ) : (
            <span
              className={styles.state}
              data-on={tool.enabled ? 'true' : undefined}
            >
              {tool.enabled ? t('session.enabled') : t('session.disabled')}
            </span>
          )}
        </div>
      ))}
    </div>
  )
}
