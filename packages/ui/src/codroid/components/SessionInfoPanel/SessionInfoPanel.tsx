import { t as translate, useI18n } from '../../i18n'
import type { AvatarView, SessionInfoView } from '../../model'
import { formatClock, formatDayLabel } from '../../utils/format'
import { Avatar } from '../Avatar/Avatar'
import styles from './SessionInfoPanel.module.css'

export interface SessionInfoPanelProps {
  info: SessionInfoView
  /**
   * 会话没有自己的头像：沿用所属机器人的身份块。
   *
   * 头像由 id 稳定派生，所以这里传机器人 id 而不是会话 id——否则胶囊（机器人
   * id）和面板（会话 id）会画出两枚不同的头像。
   */
  avatarId?: string
  avatarName?: string
  avatar?: AvatarView
  className?: string
}

// 仅保留键名；文案在渲染期按当前语言取。
const PURPOSE_KEYS = {
  general: 'session.purposeGeneral',
  run: 'session.purposeRun',
  explore: 'session.purposeExplore',
} as const

const STATUS_KEYS = {
  idle: 'session.statusIdle',
  running: 'session.statusRunning',
  waiting: 'session.statusWaiting',
  error: 'session.statusError',
} as const

const MODE_KEYS = {
  confirm: 'session.modeConfirm',
  autonomous: 'session.modeAutonomousFull',
  full_access: 'session.modeFullAccess',
} as const

function timestamp(value?: number): string {
  if (!value) return translate('common.unknown')
  return `${formatDayLabel(value)} ${formatClock(value)}`
}

/**
 * 会话信息：归属、模型、工作区、计划态与工具权限。
 *
 * 只读视图。数据来自 `session.get`，是会话这一层真正生效的配置；项目会话的
 * 资料页展示它，而不是跳去它所属机器人的资料。
 */
export function SessionInfoPanel({
  info,
  avatarId,
  avatarName,
  avatar,
  className,
}: SessionInfoPanelProps) {
  const { t, tn } = useI18n()
  const unrestricted = info.toolAllow === null
  const allowed = (info.toolAllow ?? []).filter(
    (name) => !info.toolDeny.includes(name),
  )
  const origin = [info.projectName, info.botName].filter(Boolean).join(' · ')
  const planLabel = info.plan.planning
    ? t('session.planningReadOnly')
    : info.plan.approvedPlan
      ? t('session.planApproved')
      : t('session.planExecutable')

  return (
    <div className={[styles.panel, className ?? ''].filter(Boolean).join(' ')}>
      <div className={styles.hero}>
        <Avatar
          id={avatarId ?? info.botId ?? info.id}
          name={avatarName ?? info.botName ?? info.title}
          imageUrl={avatar?.imageUrl}
          emoji={avatar?.emoji}
          color={avatar?.color}
          shape={avatar?.shape}
          eye={avatar?.eye}
          size={40}
        />
        <div className={styles.heroText}>
          <span className={styles.heroName}>
            {info.title || avatarName || t('common.session')}
          </span>
          <span className={styles.heroMeta}>
            {origin || t('session.freeSession')}
            {info.status ? ` · ${t(STATUS_KEYS[info.status])}` : ''}
          </span>
        </div>
      </div>

      <section>
        <p className={styles.groupLabel}>{t('session.ownership')}</p>
        <div className={styles.card}>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('common.project')}</span>
            <span className={styles.rowValue}>
              {info.projectName ?? (
                <span className={styles.muted}>{t('session.noProject')}</span>
              )}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('common.bot')}</span>
            <span className={styles.rowValue}>
              {info.botName ?? (
                <span className={styles.muted}>{t('common.none')}</span>
              )}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('session.parentSession')}</span>
            <span className={styles.rowValue}>
              {info.parent ? (
                <span className={styles.mono}>{info.parent}</span>
              ) : (
                <span className={styles.muted}>{t('session.rootSession')}</span>
              )}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('session.sessionId')}</span>
            <span className={[styles.rowValue, styles.mono].join(' ')}>
              {info.id}
            </span>
          </div>
        </div>
      </section>

      <section>
        <p className={styles.groupLabel}>{t('session.modelAndWorkspace')}</p>
        <div className={styles.card}>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('common.model')}</span>
            <span className={[styles.rowValue, styles.mono].join(' ')}>
              {info.model}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('session.purpose')}</span>
            <span className={styles.rowValue}>
              {t(PURPOSE_KEYS[info.purpose])}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('session.executionMode')}</span>
            <span className={styles.rowValue}>{t(MODE_KEYS[info.mode])}</span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>
              {t('session.workingDirectory')}
            </span>
            <span className={[styles.rowValue, styles.mono].join(' ')}>
              {info.cwd}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>Worktree</span>
            <span className={styles.rowValue}>
              {info.worktree ? (
                <span className={styles.mono}>{info.worktree}</span>
              ) : (
                <span className={styles.muted}>{t('session.projectRoot')}</span>
              )}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('common.message')}</span>
            <span className={styles.rowValue}>
              {info.messageCount === undefined
                ? '—'
                : tn('common.messagesCount', info.messageCount)}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('common.createdAt')}</span>
            <span className={styles.rowValue}>{timestamp(info.createdAt)}</span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('common.updatedAt')}</span>
            <span className={styles.rowValue}>{timestamp(info.updatedAt)}</span>
          </div>
        </div>
      </section>

      <section>
        <p className={styles.groupLabel}>{t('session.plan')}</p>
        <div className={styles.card}>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('common.status')}</span>
            <span className={styles.rowValue}>{planLabel}</span>
          </div>
          {info.plan.reason ? (
            <div className={styles.row}>
              <span className={styles.rowLabel}>{t('session.reason')}</span>
              <span className={styles.rowValue}>{info.plan.reason}</span>
            </div>
          ) : null}
          {info.plan.approvedPlan ? (
            <pre className={styles.instructions}>{info.plan.approvedPlan}</pre>
          ) : null}
        </div>
      </section>

      <section>
        <p className={styles.groupLabel}>{t('session.toolPermissions')}</p>
        <div className={styles.card}>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('session.allowed')}</span>
            <span className={styles.rowValue}>
              {unrestricted ? (
                <span className={styles.muted}>
                  {t('session.unrestricted')}
                </span>
              ) : allowed.length === 0 ? (
                <span className={styles.muted}>{t('common.none')}</span>
              ) : (
                <span className={styles.pillRow}>
                  {allowed.map((name) => (
                    <span key={name} className={styles.pill}>
                      {name}
                    </span>
                  ))}
                </span>
              )}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('session.denied')}</span>
            <span className={styles.rowValue}>
              {info.toolDeny.length === 0 ? (
                <span className={styles.muted}>{t('common.none')}</span>
              ) : (
                <span className={styles.pillRow}>
                  {info.toolDeny.map((name) => (
                    <span key={name} className={styles.pill} data-tone="off">
                      {name}
                    </span>
                  ))}
                </span>
              )}
            </span>
          </div>
        </div>
      </section>
    </div>
  )
}
