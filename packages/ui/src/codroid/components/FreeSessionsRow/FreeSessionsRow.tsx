import { t } from '../../i18n'
import { ChevronRightIcon, InboxIcon, PlusIcon } from '../../icons'
import styles from './FreeSessionsRow.module.css'

export interface FreeSessionsRowProps {
  expanded?: boolean
  /** 成员数量；为 0 时不显示展开箭头，也没有可展开的内容。 */
  count?: number
  /** 组内有未读会话；收起时在标题前显示圆点。 */
  unread?: boolean
  /** 飞行动画期间隐藏落点，避免出现两个圆点。 */
  hideUnreadDot?: boolean
  label?: string
  onToggle?: () => void
  /** 行尾新增按钮：创建自由会话；不传则不显示。 */
  onAdd?: () => void
}

/** 自由会话分组行：与项目行同构，收纳不属于任何项目的会话。 */
export function FreeSessionsRow({
  expanded = false,
  count = 0,
  unread = false,
  hideUnreadDot = false,
  label = t('project.freeSessions'),
  onToggle,
  onAdd,
}: FreeSessionsRowProps) {
  const expandable = count > 0
  return (
    // 分组语义由外层 tree 与行内按钮承担；这层只是排版容器。
    <div className={styles.row} data-expanded={expanded ? 'true' : undefined}>
      <button
        type="button"
        className={styles.main}
        onClick={expandable ? onToggle : undefined}
      >
        {expandable ? (
          <span
            className={styles.chevronIcon}
            data-expanded={expanded ? 'true' : undefined}
            aria-hidden="true"
          >
            <ChevronRightIcon size={12} />
          </span>
        ) : (
          <span className={styles.chevronSpacer} />
        )}
        <InboxIcon size={13} className={styles.icon} />
        <span
          className={styles.unreadSlot}
          data-unread-dot={unread ? 'free' : undefined}
          aria-hidden="true"
        >
          {unread ? (
            <span
              className={styles.unreadDot}
              data-hidden={hideUnreadDot ? 'true' : undefined}
            />
          ) : null}
        </span>
        <span className={styles.name}>{label}</span>
      </button>
      {onAdd ? (
        <button
          type="button"
          className={styles.add}
          aria-label={t('project.newSession')}
          title={t('project.newSession')}
          onClick={onAdd}
        >
          <PlusIcon size={12} />
        </button>
      ) : null}
    </div>
  )
}
