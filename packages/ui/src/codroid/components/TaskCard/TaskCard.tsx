import { useI18n } from '../../i18n'
import type { TaskStatus, TaskView } from '../../model'
import {
  formatDuration,
  formatPercent,
  formatRelativeTime,
} from '../../utils/format'
import type { StatusTone } from '../StatusPill/StatusPill'
import { StatusPill } from '../StatusPill/StatusPill'
import styles from './TaskCard.module.css'

// 仅保留键名与色调；文案在渲染期按当前语言取。
const STATUS_TONE: Record<TaskStatus, StatusTone> = {
  queued: 'neutral',
  running: 'accent',
  done: 'success',
  failed: 'danger',
  cancelled: 'muted',
}

const STATUS_KEYS = {
  queued: 'session.taskQueued',
  running: 'session.taskRunning',
  done: 'session.taskDone',
  failed: 'session.taskFailed',
  cancelled: 'session.taskCancelled',
} as const

export interface TaskCardProps {
  task: TaskView
  botName?: string
  projectName?: string
  selected?: boolean
  onSelect?: (task: TaskView) => void
  className?: string
}

/** 任务卡片：标题、状态、来源与进度。 */
export function TaskCard({
  task,
  botName,
  projectName,
  selected = false,
  onSelect,
  className,
}: TaskCardProps) {
  const { t } = useI18n()
  const showProgress = task.status === 'running' && task.progress !== undefined
  const source = [botName, projectName].filter(Boolean).join(' · ')

  return (
    <button
      type="button"
      className={[styles.card, className ?? ''].filter(Boolean).join(' ')}
      data-selected={selected ? 'true' : undefined}
      onClick={() => onSelect?.(task)}
      aria-pressed={selected}
    >
      <div className={styles.head}>
        <span className={styles.title}>{task.title}</span>
        <StatusPill
          label={t(STATUS_KEYS[task.status])}
          tone={STATUS_TONE[task.status]}
        />
      </div>

      {task.summary ? <p className={styles.summary}>{task.summary}</p> : null}

      <div className={styles.meta}>
        {source ? <span className={styles.source}>{source}</span> : null}
        <span className={styles.time}>
          {formatRelativeTime(task.updatedAt ?? task.createdAt)}
        </span>
      </div>

      {showProgress ? (
        <div className={styles.progressRow}>
          <div
            className={styles.track}
            role="progressbar"
            aria-label={t('session.taskProgress')}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round((task.progress ?? 0) * 100)}
          >
            <span
              className={styles.bar}
              style={{ width: formatPercent(task.progress) }}
            />
          </div>
          <span className={styles.percent}>{formatPercent(task.progress)}</span>
        </div>
      ) : null}

      {task.status === 'done' && task.updatedAt ? (
        <span className="srOnly">
          {t('session.durationLabel', {
            duration: formatDuration(task.updatedAt - task.createdAt),
          })}
        </span>
      ) : null}
    </button>
  )
}
