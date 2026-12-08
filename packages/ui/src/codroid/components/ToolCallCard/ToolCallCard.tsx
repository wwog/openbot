import type { ComponentType } from 'react'
import { useState } from 'react'
import {
  ChevronDownIcon,
  FileIcon,
  GlobeIcon,
  SearchIcon,
  TerminalIcon,
  WrenchIcon,
} from '../../icons'
import { useI18n } from '../../i18n'
import type { ToolCallView, ToolKind, ToolStatus } from '../../model'
import { formatDuration } from '../../utils/format'
import type { StatusTone } from '../StatusPill/StatusPill'
import { StatusPill } from '../StatusPill/StatusPill'
import styles from './ToolCallCard.module.css'

const KIND_ICONS: Record<ToolKind, ComponentType<{ size?: number }>> = {
  read: FileIcon,
  write: FileIcon,
  search: SearchIcon,
  shell: TerminalIcon,
  network: GlobeIcon,
  other: WrenchIcon,
}

// 仅保留键名与色调；文案在渲染期按当前语言取。
const STATUS_TONE: Record<ToolStatus, StatusTone> = {
  pending: 'muted',
  running: 'accent',
  success: 'success',
  error: 'danger',
}

const STATUS_KEYS = {
  pending: 'session.toolPending',
  running: 'session.toolRunning',
  success: 'session.toolSuccess',
  error: 'session.toolError',
} as const

export interface ToolCallCardProps {
  call: ToolCallView
  defaultOpen?: boolean
  className?: string
}

/** 工具调用卡片：默认折叠为一行，展开后查看输入与输出。 */
export function ToolCallCard({
  call,
  defaultOpen = false,
  className,
}: ToolCallCardProps) {
  const { t } = useI18n()
  const hasDetails = Boolean(call.input || call.output)
  const [open, setOpen] = useState(defaultOpen)
  const Icon = KIND_ICONS[call.kind] ?? WrenchIcon

  const headerInner = (
    <>
      <span className={styles.kindIcon} data-kind={call.kind}>
        <Icon size={13} />
      </span>
      <span className={styles.name}>{call.name}</span>
      {call.summary ? (
        <span className={styles.summary}>{call.summary}</span>
      ) : null}
      <span className={styles.meta}>
        {call.durationMs !== undefined ? (
          <span className={styles.duration}>
            {formatDuration(call.durationMs)}
          </span>
        ) : null}
        <StatusPill
          label={t(STATUS_KEYS[call.status])}
          tone={STATUS_TONE[call.status]}
          className={styles.pill}
        />
        {hasDetails ? (
          <span
            className={styles.chevron}
            data-open={open ? 'true' : undefined}
          >
            <ChevronDownIcon size={12} />
          </span>
        ) : null}
      </span>
    </>
  )

  return (
    <div
      className={[styles.card, className ?? ''].filter(Boolean).join(' ')}
      data-status={call.status}
    >
      {hasDetails ? (
        <button
          type="button"
          className={styles.header}
          onClick={() => setOpen((current) => !current)}
          aria-expanded={open}
        >
          {headerInner}
        </button>
      ) : (
        <div className={styles.header}>{headerInner}</div>
      )}

      {hasDetails && open ? (
        <div className={styles.details}>
          {call.input ? (
            <div className={styles.detailBlock}>
              <span className={styles.detailLabel}>{t('common.input')}</span>
              <pre className={styles.pre}>{call.input}</pre>
            </div>
          ) : null}
          {call.output ? (
            <div className={styles.detailBlock}>
              <span className={styles.detailLabel}>{t('common.output')}</span>
              <pre className={styles.pre}>{call.output}</pre>
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  )
}
