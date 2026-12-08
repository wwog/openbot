import type { ReactNode } from 'react'
import { TasksIcon } from '../../icons'
import { useI18n } from '../../i18n'
import type { TaskView } from '../../model'
import { EmptyState } from '../EmptyState/EmptyState'
import { TaskCard } from '../TaskCard/TaskCard'
import styles from './TaskList.module.css'

export interface TaskListProps {
  tasks: TaskView[]
  selectedId?: string
  onSelect?: (task: TaskView) => void
  botNameById?: Record<string, string>
  projectNameById?: Record<string, string>
  emptyState?: ReactNode
  className?: string
}

/** 任务列表；空状态可替换。 */
export function TaskList({
  tasks,
  selectedId,
  onSelect,
  botNameById,
  projectNameById,
  emptyState,
  className,
}: TaskListProps) {
  const { t } = useI18n()
  if (tasks.length === 0) {
    return (
      <div className={className}>
        {emptyState ?? (
          <EmptyState
            icon={<TasksIcon size={18} />}
            title={t('session.noTasks')}
            description={t('session.noTasksHint')}
          />
        )}
      </div>
    )
  }

  return (
    <div
      className={[styles.list, className ?? ''].filter(Boolean).join(' ')}
      role="list"
    >
      {tasks.map((task) => (
        <div key={task.id} role="listitem">
          <TaskCard
            task={task}
            selected={task.id === selectedId}
            onSelect={onSelect}
            botName={task.botId ? botNameById?.[task.botId] : undefined}
            projectName={
              task.projectId ? projectNameById?.[task.projectId] : undefined
            }
          />
        </div>
      ))}
    </div>
  )
}
