import { useI18n } from '../../i18n'
import type { AvatarView, BotInfoView } from '../../model'
import { Avatar } from '../Avatar/Avatar'
import styles from './BotInfoPanel.module.css'

export interface BotInfoPanelProps {
  info: BotInfoView
  /**
   * 胶囊里的同一枚头像。
   *
   * 头像由 id 派生、落地即固定；这里传与胶囊一致的 id 和显式配色，避免面板
   * 里出现另一张脸。
   */
  avatarId?: string
  avatarName?: string
  avatar?: AvatarView
  className?: string
}

function truth(value: boolean, on: string, off: string): string {
  return value ? on : off
}

/**
 * 机器人信息：身份、模型、工具、记忆、消息策略与约束。
 *
 * 只读视图。数据来自 `bot.get` 与 `bot.memory.list`，因此面板里的每一项都是
 * SDK 真正生效的配置，而不是 UI 自己维护的一份说明。
 */
export function BotInfoPanel({
  info,
  avatarId,
  avatarName,
  avatar,
  className,
}: BotInfoPanelProps) {
  const { t } = useI18n()
  const unrestricted = info.toolAllow === null
  const allowed = (info.toolAllow ?? []).filter(
    (name) => !info.toolDeny.includes(name),
  )
  const blocked = info.toolDeny

  const listText = (values: string[] | null): string => {
    if (values === null) return t('common.unlimited')
    if (values.length === 0) return t('common.none')
    return values.join(t('bot.listSeparator'))
  }

  return (
    <div className={[styles.panel, className ?? ''].filter(Boolean).join(' ')}>
      <div className={styles.hero}>
        <Avatar
          id={avatarId ?? info.id}
          name={avatarName ?? info.name}
          imageUrl={avatar?.imageUrl}
          emoji={avatar?.emoji}
          color={avatar?.color}
          shape={avatar?.shape}
          eye={avatar?.eye}
          size={40}
        />
        <div className={styles.heroText}>
          <span className={styles.heroName}>{info.name}</span>
          <span className={styles.heroMeta}>
            {info.role || t('bot.genericAssistant')}
            {info.description ? ` · ${info.description}` : ''}
          </span>
        </div>
      </div>

      <section>
        <p className={styles.groupLabel}>{t('bot.modelAndIdentity')}</p>
        <div className={styles.card}>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('common.model')}</span>
            <span className={[styles.rowValue, styles.mono].join(' ')}>
              {info.model}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.botId')}</span>
            <span className={[styles.rowValue, styles.mono].join(' ')}>
              {info.id}
            </span>
          </div>
          {info.externalId ? (
            <div className={styles.row}>
              <span className={styles.rowLabel}>{t('bot.externalId')}</span>
              <span className={[styles.rowValue, styles.mono].join(' ')}>
                {info.externalId}
              </span>
            </div>
          ) : null}
          {info.instructions ? (
            <pre className={styles.instructions}>{info.instructions}</pre>
          ) : (
            <div className={styles.row}>
              <span className={styles.rowLabel}>{t('bot.instructions')}</span>
              <span className={[styles.rowValue, styles.muted].join(' ')}>
                {t('bot.instructionsUnset')}
              </span>
            </div>
          )}
        </div>
      </section>

      <section>
        <p className={styles.groupLabel}>{t('bot.toolPermissions')}</p>
        <div className={styles.card}>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.allowed')}</span>
            <span className={styles.rowValue}>
              {unrestricted ? (
                <span className={styles.muted}>
                  {t('bot.unrestrictedTools')}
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
            <span className={styles.rowLabel}>{t('bot.denied')}</span>
            <span className={styles.rowValue}>
              {blocked.length === 0 ? (
                <span className={styles.muted}>{t('common.none')}</span>
              ) : (
                <span className={styles.pillRow}>
                  {blocked.map((name) => (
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

      <section>
        <p className={styles.groupLabel}>{t('bot.memory')}</p>
        <div className={styles.card}>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('common.status')}</span>
            <span className={styles.rowValue}>
              {info.memory.enabled
                ? t('bot.memoryEnabled')
                : t('bot.memoryDisabled')}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.memoryLimit')}</span>
            <span className={styles.rowValue}>
              {t('bot.memoryBudget', {
                docs: info.memory.maxDocs,
                tokens: info.memory.injectBudgetTokens,
              })}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.autoEvolve')}</span>
            <span className={styles.rowValue}>
              {truth(
                info.memory.evolveOnRun,
                t('bot.memoryEvolveOn'),
                t('bot.off'),
              )}
            </span>
          </div>
          {info.memory.docs.length === 0 ? (
            <p className={styles.emptyHint}>
              {info.memory.enabled
                ? t('bot.noMemoryDocs')
                : t('bot.memoryDocsHint')}
            </p>
          ) : (
            info.memory.docs.map((doc) => (
              <div key={doc.id} className={styles.memoryRow}>
                <span className={styles.memoryTitle}>
                  {doc.title}
                  <span className={styles.memoryCategory}>
                    {' '}
                    · {doc.category}
                  </span>
                </span>
                <span className={styles.memoryDescription}>
                  {doc.description}
                </span>
              </div>
            ))
          )}
        </div>
      </section>

      <section>
        <p className={styles.groupLabel}>{t('bot.messaging')}</p>
        <div className={styles.card}>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.botMessages')}</span>
            <span className={styles.rowValue}>
              {truth(info.messaging.enabled, t('bot.messagingOn'), t('bot.off'))}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.canSendTo')}</span>
            <span className={styles.rowValue}>
              {listText(info.messaging.canMessage)}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.canReceive')}</span>
            <span className={styles.rowValue}>
              {listText(info.messaging.canReceive)}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.hopsTtl')}</span>
            <span className={styles.rowValue}>
              {t('bot.hopsTtlValue', {
                hops: info.messaging.maxHops,
                secs: info.messaging.ttlSecs,
              })}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.externalChannels')}</span>
            <span className={styles.rowValue}>
              {info.channels.length === 0 ? (
                <span className={styles.muted}>{t('bot.notBound')}</span>
              ) : (
                <span className={styles.pillRow}>
                  {info.channels.map((channel) => (
                    <span key={channel} className={styles.pill}>
                      {channel}
                    </span>
                  ))}
                </span>
              )}
            </span>
          </div>
        </div>
      </section>

      <section>
        <p className={styles.groupLabel}>{t('bot.constraints')}</p>
        <div className={styles.card}>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.readOnly')}</span>
            <span className={styles.rowValue}>
              {truth(info.constraints.readOnly, t('bot.yes'), t('bot.no'))}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.visibleProjects')}</span>
            <span className={styles.rowValue}>
              {listText(info.constraints.allowedProjects)}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.deniedProjects')}</span>
            <span className={styles.rowValue}>
              {info.constraints.deniedProjects.length === 0
                ? t('common.none')
                : info.constraints.deniedProjects.join(t('bot.listSeparator'))}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.transcriptAccess')}</span>
            <span className={styles.rowValue}>
              {info.constraints.transcriptAccess}
            </span>
          </div>
          <div className={styles.row}>
            <span className={styles.rowLabel}>{t('bot.scanBudget')}</span>
            <span className={styles.rowValue}>
              {t('bot.scanBudgetValue', {
                rows: info.constraints.scanMaxRows,
                ms: info.constraints.scanDeadlineMs,
              })}
            </span>
          </div>
        </div>
      </section>
    </div>
  )
}
