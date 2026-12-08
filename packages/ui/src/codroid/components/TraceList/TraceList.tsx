import type { ComponentType } from 'react'
import {
  ActivityIcon,
  ChatIcon,
  CheckIcon,
  SparkIcon,
  WrenchIcon,
} from '../../icons'
import { useI18n } from '../../i18n'
import type { TraceKind, TraceView } from '../../model'
import { formatClock, formatDayLabel, formatDuration } from '../../utils/format'
import { EmptyState } from '../EmptyState/EmptyState'
import styles from './TraceList.module.css'

const KIND_ICONS: Record<TraceKind, ComponentType<{ size?: number }>> = {
  message: ChatIcon,
  model: SparkIcon,
  tool: WrenchIcon,
  approval: CheckIcon,
  system: ActivityIcon,
}

// 仅保留键名；文案在渲染期按当前语言取。
const STATUS_KEYS = {
  running: 'session.turnRunning',
  success: 'session.turnCompleted',
  error: 'session.turnFailed',
} as const

export interface TraceListProps {
  traces: TraceView[]
  selectedId?: string
  onSelect?: (trace: TraceView) => void
  className?: string
}

interface TraceGroup {
  day: string
  items: TraceView[]
}

function groupByDay(traces: TraceView[]): TraceGroup[] {
  const groups: TraceGroup[] = []
  for (const trace of traces) {
    const day = formatDayLabel(trace.timestamp)
    const current = groups[groups.length - 1]
    if (!current || current.day !== day) {
      groups.push({ day, items: [trace] })
    } else {
      current.items.push(trace)
    }
  }
  return groups
}

/** 活动流：按天分组的内嵌列表，适合放进详情页。 */
export function TraceList({
  traces,
  selectedId,
  onSelect,
  className,
}: TraceListProps) {
  const { t } = useI18n()
  if (traces.length === 0) {
    return (
      <div className={className}>
        <EmptyState
          icon={<ActivityIcon size={18} />}
          title={t('session.noActivity')}
          description={t('session.noActivityHint')}
        />
      </div>
    )
  }

  return (
    <div
      className={[styles.list, className ?? ''].filter(Boolean).join(' ')}
      role="list"
    >
      {groupByDay(traces).map((group) => (
        <section key={group.day} className={styles.groupSection}>
          <div className={styles.day} role="presentation">
            {group.day}
          </div>
          <div className={styles.group}>
            {group.items.map((trace) => {
              const Icon = KIND_ICONS[trace.kind] ?? ActivityIcon
              const duration = formatDuration(trace.durationMs)
              return (
                <button
                  key={trace.id}
                  type="button"
                  role="listitem"
                  className={styles.item}
                  data-selected={trace.id === selectedId ? 'true' : undefined}
                  onClick={() => onSelect?.(trace)}
                >
                  <span className={styles.kindIcon}>
                    <Icon size={14} />
                  </span>
                  <span className={styles.content}>
                    <span className={styles.title}>{trace.title}</span>
                    {trace.detail ? (
                      <span className={styles.detail}>{trace.detail}</span>
                    ) : null}
                  </span>
                  <span className={styles.meta}>
                    {duration ? (
                      <span className={styles.duration}>{duration}</span>
                    ) : null}
                    <span className={styles.status} data-status={trace.status}>
                      {t(STATUS_KEYS[trace.status])}
                    </span>
                    <span className={styles.time}>
                      {formatClock(trace.timestamp)}
                    </span>
                  </span>
                </button>
              )
            })}
          </div>
        </section>
      ))}
    </div>
  )
}
