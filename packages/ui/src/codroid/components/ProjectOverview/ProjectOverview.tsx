import { useI18n } from '../../i18n'
import type { BotView, ProjectView, SessionView } from '../../model'
import { formatRelativeTime } from '../../utils/format'
import { Avatar } from '../Avatar/Avatar'
import { UnreadBadge } from '../UnreadBadge/UnreadBadge'
import styles from './ProjectOverview.module.css'

export interface ProjectOverviewProps {
  project: ProjectView
  bot?: BotView
  sessions: SessionView[]
  onSelectSession: (session: SessionView) => void
  onStartSession?: () => void
  className?: string
}

/** 项目概览：名称、路径、主操作与会话内嵌列表；不使用仪表盘卡片。 */
export function ProjectOverview({
  project,
  bot,
  sessions,
  onSelectSession,
  onStartSession,
  className,
}: ProjectOverviewProps) {
  const { t } = useI18n()
  return (
    <div
      className={[styles.overview, className ?? ''].filter(Boolean).join(' ')}
    >
      <header className={styles.head}>
        <div className={styles.identity}>
          {bot ? (
            <Avatar
              id={bot.id}
              name={bot.name}
              imageUrl={bot.avatar?.imageUrl}
              emoji={bot.avatar?.emoji}
              color={bot.avatar?.color}
              shape={bot.avatar?.shape}
              eye={bot.avatar?.eye}
              size={34}
              running={bot.status === 'busy'}
            />
          ) : null}
          <div className={styles.text}>
            <h2 className={styles.name}>{project.name}</h2>
            {project.path ? (
              <p className={styles.path}>{project.path}</p>
            ) : null}
            {bot ? <p className={styles.bot}>{bot.name}</p> : null}
          </div>
        </div>
        <button
          type="button"
          className={styles.primary}
          onClick={onStartSession}
          disabled={!onStartSession}
        >
          {t('project.startSession')}
        </button>
      </header>

      <section
        className={styles.sessions}
        aria-label={t('project.projectSessions')}
      >
        <div className={styles.sectionLabel}>
          {t('common.session')}
          {sessions.length > 0 ? (
            <span className={styles.count}>{sessions.length}</span>
          ) : null}
        </div>
        <div className={styles.group} role="list">
          {sessions.length === 0 ? (
            <p className={styles.empty}>{t('project.noSessionsOverview')}</p>
          ) : (
            sessions.map((session) => (
              <button
                key={session.id}
                type="button"
                role="listitem"
                className={styles.sessionRow}
                data-active={session.active ? 'true' : undefined}
                onClick={() => onSelectSession(session)}
              >
                <span className={styles.sessionTitle}>{session.title}</span>
                <span className={styles.sessionMeta}>
                  {session.preview ? (
                    <span className={styles.preview}>{session.preview}</span>
                  ) : null}
                  {session.timestamp ? (
                    <span className={styles.time}>
                      {formatRelativeTime(session.timestamp)}
                    </span>
                  ) : null}
                  <UnreadBadge count={session.unread ?? 0} />
                </span>
              </button>
            ))
          )}
        </div>
      </section>
    </div>
  )
}
