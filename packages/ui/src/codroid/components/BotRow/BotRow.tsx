import type { CSSProperties, MouseEvent as ReactMouseEvent } from 'react'
import { useI18n } from '../../i18n'
import { BellOffIcon, ChevronRightIcon, PinIcon } from '../../icons'
import type { BotView } from '../../model'
import { formatRelativeTime } from '../../utils/format'
import { Avatar } from '../Avatar/Avatar'
import { RippleLayer } from '../Ripple/RippleLayer'
import { useRipple } from '../Ripple/useRipple'
import { statusLabel } from '../StatusDot/StatusDot'
import { UnreadBadge } from '../UnreadBadge/UnreadBadge'
import styles from './BotRow.module.css'

export interface BotRowProps {
  bot: BotView
  expanded?: boolean
  expandable?: boolean
  selected?: boolean
  depth?: number
  onToggle?: () => void
  onSelect?: () => void
  /** 右键菜单锚点；不传则整行不响应右键。 */
  onContextMenu?: (event: ReactMouseEvent<HTMLElement>) => void
}

/** 机器人行：分组入口，承载头像、预览、时间与蓝色未读。 */
export function BotRow({
  bot,
  expanded = false,
  expandable = false,
  selected = false,
  depth = 0,
  onToggle,
  onSelect,
  onContextMenu,
}: BotRowProps) {
  const { t } = useI18n()
  const style = { '--depth': depth } as CSSProperties
  const { ripples, spawnRipple } = useRipple()

  return (
    <div
      className={styles.row}
      style={style}
      data-selected={selected ? 'true' : undefined}
      role="treeitem"
      aria-level={depth + 1}
      aria-selected={selected}
      aria-expanded={expandable ? expanded : undefined}
      onClick={onSelect}
      onPointerDown={spawnRipple}
      onContextMenu={onContextMenu}
    >
      {expandable ? (
        <button
          type="button"
          className={styles.chevron}
          onClick={(event) => {
            event.stopPropagation()
            onToggle?.()
          }}
          aria-label={
            expanded
              ? t('bot.collapseRow', { name: bot.name })
              : t('bot.expandRow', { name: bot.name })
          }
          aria-expanded={expanded}
        >
          <span
            className={styles.chevronIcon}
            data-expanded={expanded ? 'true' : undefined}
          >
            <ChevronRightIcon size={12} />
          </span>
        </button>
      ) : null}
      <RippleLayer ripples={ripples} />
      <button type="button" className={styles.main}>
        <Avatar
          id={bot.id}
          name={bot.name}
          imageUrl={bot.avatar?.imageUrl}
          emoji={bot.avatar?.emoji}
          color={bot.avatar?.color}
          shape={bot.avatar?.shape}
          eye={bot.avatar?.eye}
          size={40}
          running={bot.status === 'busy'}
        />
        <span className={styles.content}>
          <span className={styles.top}>
            <span className={styles.name}>{bot.name}</span>
            <span className="srOnly">
              {bot.statusLabel ?? statusLabel(bot.status)}
            </span>
            {bot.pinned ? (
              <span className={styles.flag} title={t('bot.pinned')}>
                <PinIcon size={11} />
              </span>
            ) : null}
            {bot.muted ? (
              <span className={styles.flag} title={t('bot.muted')}>
                <BellOffIcon size={11} />
              </span>
            ) : null}
            {bot.lastActiveAt ? (
              <span className={styles.time}>
                {formatRelativeTime(bot.lastActiveAt)}
              </span>
            ) : null}
          </span>
          <span className={styles.bottom}>
            <span className={styles.preview}>
              {bot.preview ?? t('bot.noMessages')}
            </span>
            <UnreadBadge
              count={bot.unread ?? 0}
              variant={bot.muted ? 'muted' : 'accent'}
            />
          </span>
        </span>
      </button>
    </div>
  )
}
