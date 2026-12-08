import type { CSSProperties, MouseEvent as ReactMouseEvent } from 'react'
import { useI18n } from '../../i18n'
import {
  BellOffIcon,
  ChevronRightIcon,
  FolderIcon,
  PinIcon,
  PlusIcon,
  SettingsIcon,
} from '../../icons'
import type { ProjectView } from '../../model'
import { RippleLayer } from '../Ripple/RippleLayer'
import { useRipple } from '../Ripple/useRipple'
import styles from './ProjectRow.module.css'

export interface ProjectRowProps {
  project: ProjectView
  expanded?: boolean
  depth?: number
  onToggle?: () => void
  /** 行尾的新增按钮：在项目下创建会话；不传则不显示。 */
  onAdd?: () => void
  /** 行尾齿轮：打开项目主页 / 默认配置；hover 才出现。 */
  onSettings?: () => void
  /** 右键菜单：管理动作与「打开项目主页」。 */
  onContextMenu?: (event: ReactMouseEvent<HTMLElement>) => void
  /** 飞行动画期间隐藏落点，避免出现两个圆点。 */
  hideUnreadDot?: boolean
}

/**
 * 项目行：点击整行展开 / 收起；行尾齿轮进入项目主页。
 *
 * 数量与选中态都不渲染：会话挂在下面，父级再显示数字或底色的信息是重复的。
 */
export function ProjectRow({
  project,
  expanded = false,
  depth = 0,
  onToggle,
  onAdd,
  onSettings,
  onContextMenu,
  hideUnreadDot = false,
}: ProjectRowProps) {
  const { t } = useI18n()
  const style = { '--depth': depth } as CSSProperties
  const expandable = project.sessions.length > 0
  const unread = (project.unread ?? 0) > 0 && !expanded
  const { ripples, spawnRipple } = useRipple()

  return (
    <div
      className={styles.row}
      style={style}
      data-muted={project.muted ? 'true' : undefined}
      role="treeitem"
      tabIndex={-1}
      aria-level={depth + 1}
      aria-expanded={expandable ? expanded : undefined}
      onContextMenu={onContextMenu}
    >
      <RippleLayer ripples={ripples} />
      <button
        type="button"
        className={styles.main}
        title={project.path}
        onClick={expandable ? onToggle : undefined}
        onPointerDown={spawnRipple}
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
        <FolderIcon size={13} className={styles.icon} />
        <span
          className={styles.unreadSlot}
          data-unread-dot={unread ? `project:${project.id}` : undefined}
          aria-hidden="true"
        >
          {unread ? (
            <span
              className={styles.unreadDot}
              data-muted={project.muted ? 'true' : undefined}
              data-hidden={hideUnreadDot ? 'true' : undefined}
            />
          ) : null}
        </span>
        <span className={styles.name}>{project.name}</span>
        {project.pinned ? (
            <span className={styles.flag} title={t('bot.pinned')}>
            <PinIcon size={10} />
          </span>
        ) : null}
        {project.muted ? (
            <span className={styles.flag} title={t('bot.muted')}>
            <BellOffIcon size={10} />
          </span>
        ) : null}
      </button>
      {onSettings ? (
        <button
          type="button"
          className={styles.settings}
          aria-label={t('project.projectHomeSettingsAria', {
            name: project.name,
          })}
          title={t('project.projectHomeSettings')}
          onClick={onSettings}
        >
          <SettingsIcon size={12} />
        </button>
      ) : null}
      {onAdd ? (
        <button
          type="button"
          className={styles.add}
          aria-label={t('project.newSessionInProject', { name: project.name })}
          title={t('project.newSessionInProject', { name: project.name })}
          onClick={onAdd}
        >
          <PlusIcon size={12} />
        </button>
      ) : null}
    </div>
  )
}
