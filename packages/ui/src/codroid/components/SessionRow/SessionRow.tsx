import type { CSSProperties, MouseEvent as ReactMouseEvent } from 'react'
import { useI18n } from '../../i18n'
import { ArchiveIcon, BellOffIcon, PinIcon } from '../../icons'
import type { SessionView } from '../../model'
import { formatRelativeTime } from '../../utils/format'
import { RippleLayer } from '../Ripple/RippleLayer'
import { useRipple } from '../Ripple/useRipple'
import { StatusDot } from '../StatusDot/StatusDot'
import styles from './SessionRow.module.css'

export interface SessionRowProps {
  session: SessionView
  selected?: boolean
  depth?: number
  onSelect?: () => void
  /** 右键菜单锚点；不传则整行不响应右键。 */
  onContextMenu?: (event: ReactMouseEvent<HTMLElement>) => void
  /** 行尾归档按钮；不传则不显示。 */
  onArchive?: () => void
  /** 飞行动画期间隐藏落点，避免出现两个圆点。 */
  hideUnreadDot?: boolean
}

type Translate = ReturnType<typeof useI18n>['t']

function sessionDot(session: SessionView, t: Translate) {
  if (!session.status || session.status === 'idle') return null
  const status =
    session.status === 'error'
      ? 'error'
      : session.status === 'running'
        ? 'online'
        : 'busy'
  const label =
    session.status === 'error'
      ? t('session.sessionError')
      : session.status === 'running'
        ? t('session.sessionRunning')
        : t('session.statusWaiting')
  return (
    <StatusDot
      status={status}
      size={6}
      label={label}
      pulse={session.status === 'running'}
    />
  )
}

/** 会话行：层级最末一级，点击进入消息流。 */
export function SessionRow({
  session,
  selected = false,
  depth = 0,
  onSelect,
  onContextMenu,
  onArchive,
  hideUnreadDot = false,
}: SessionRowProps) {
  const { t } = useI18n()
  const style = { '--depth': depth } as CSSProperties
  const unread = (session.unread ?? 0) > 0
  const dot = sessionDot(session, t)
  const { ripples, spawnRipple } = useRipple()

  return (
    <div
      className={styles.row}
      style={style}
      data-selected={selected ? 'true' : undefined}
      data-muted={session.muted ? 'true' : undefined}
      data-action={onArchive ? 'true' : undefined}
      role="treeitem"
      tabIndex={-1}
      aria-level={depth + 1}
      aria-selected={selected}
      onClick={onSelect}
      onPointerDown={spawnRipple}
      onContextMenu={onContextMenu}
    >
      <RippleLayer ripples={ripples} />
      <button type="button" className={styles.main}>
        <span
          className={styles.dotSlot}
          data-unread-dot={unread ? `session:${session.id}` : undefined}
        >
          {unread ? (
            <span
              className={styles.unreadDot}
              data-muted={session.muted ? 'true' : undefined}
              data-hidden={hideUnreadDot ? 'true' : undefined}
            />
          ) : (
            (dot ?? (
              <span className={styles.dotPlaceholder} aria-hidden="true" />
            ))
          )}
        </span>
        <span className={styles.title}>{session.title}</span>
        {session.pinned ? (
          <span className={styles.flag} title={t('session.pinned')}>
            <PinIcon size={10} />
          </span>
        ) : null}
        {session.muted ? (
          <span className={styles.flag} title={t('session.muted')}>
            <BellOffIcon size={10} />
          </span>
        ) : null}
        {session.timestamp ? (
          <span className={styles.time}>
            {formatRelativeTime(session.timestamp)}
          </span>
        ) : null}
      </button>
      {onArchive ? (
        <button
          type="button"
          className={styles.archive}
          aria-label={t('session.archive')}
          title={t('session.archive')}
          // 归档按钮嵌在可选中行里：拦下点击与指针事件，避免顺带切换会话。
          onClick={(event) => {
            event.preventDefault()
            event.stopPropagation()
            onArchive()
          }}
          onPointerDown={(event) => event.stopPropagation()}
        >
          <ArchiveIcon size={13} />
        </button>
      ) : null}
    </div>
  )
}
