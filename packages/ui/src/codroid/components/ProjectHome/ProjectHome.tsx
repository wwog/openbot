import type { CSSProperties } from 'react'
import { useEffect, useMemo, useState } from 'react'
import { useI18n } from '../../i18n'
import type { MessageKey } from '../../i18n/messages'
import {
  ChevronRightIcon,
  CopyIcon,
  ExternalIcon,
  FileIcon,
  FolderIcon,
  PlusIcon,
  RefreshIcon,
  SparkIcon,
} from '../../icons'
import type {
  BotView,
  ProjectInfoView,
  ProjectRulesView,
  ProjectStatsView,
  ProjectView,
  SessionView,
  ToolInfoView,
} from '../../model'
import {
  formatClock,
  formatDayLabel,
  formatRelativeTime,
  formatTokens,
} from '../../utils/format'
import { Avatar } from '../Avatar/Avatar'
import { Button } from '../Button/Button'
import { ConfirmDialog } from '../ConfirmDialog/ConfirmDialog'
import { DetailPage } from '../DetailPage/DetailPage'
import { EmptyState } from '../EmptyState/EmptyState'
import { MetricStrip } from '../MetricStrip/MetricStrip'
import { Markdown } from '../MessageStream/Markdown'
import { StatusDot } from '../StatusDot/StatusDot'
import { Switch } from '../Switch/Switch'
import { TextField } from '../TextField/TextField'
import { ToolList } from '../ToolList/ToolList'
import { UsageMeter, usageTotal } from '../UsageMeter/UsageMeter'
import styles from './ProjectHome.module.css'

export type ProjectHomeTab = 'overview' | 'rules' | 'stats' | 'settings'

export interface ProjectHomeProps {
  project: ProjectView
  info?: ProjectInfoView
  rules: ProjectRulesView | null
  rulesLoading: boolean
  stats?: ProjectStatsView
  statsLoading: boolean
  tools: ToolInfoView[]
  toolsLoading: boolean
  bot?: BotView
  botInstructions?: string
  defaultModelLabel?: string
  sessionCount: number
  messageCount: number
  lastActiveAt?: number
  tab: ProjectHomeTab
  onTabChange: (tab: ProjectHomeTab) => void
  onStartSession: () => void
  onSelectSession: (session: SessionView) => void
  /** 统计排行里按 id 打开；不要求会话已在当前层级列表里。 */
  onOpenSession: (sessionId: string) => void
  onOpenBot?: (botId: string) => void
  onRename: (name: string) => Promise<void> | void
  onDelete: () => Promise<void> | void
  /** 切换项目记忆；已运行会话下一 turn 生效。 */
  onToggleMemory?: (enabled: boolean) => Promise<void> | void
  onToggleTool?: (name: string, enabled: boolean) => void
  onRevealPath: (path: string) => void
  onCopy: (text: string) => void
  onRefreshStats: () => void
}

const TABS: Array<{ id: ProjectHomeTab; label: MessageKey }> = [
  { id: 'overview', label: 'project.overview' },
  { id: 'rules', label: 'project.rules' },
  { id: 'stats', label: 'project.stats' },
  { id: 'settings', label: 'project.settings' },
]

function excerpt(text: string, max = 120): string {
  const flat = text
    .replace(/^#{1,6}\s+/gm, '')
    .replace(/[*_`>#-]/g, '')
    .replace(/\s+/g, ' ')
    .trim()
  return flat.length > max ? `${flat.slice(0, max)}…` : flat
}

type Translate = ReturnType<typeof useI18n>['t']

function sessionDot(session: SessionView, t: Translate) {
  if (!session.status || session.status === 'idle') {
    return <span className={styles.dotPlaceholder} aria-hidden="true" />
  }
  const status =
    session.status === 'error'
      ? ('error' as const)
      : session.status === 'running'
        ? ('online' as const)
        : ('busy' as const)
  return (
    <StatusDot
      status={status}
      size={6}
      label={
        session.status === 'error'
          ? t('project.sessionError')
          : t('project.sessionRunning')
      }
      pulse={session.status === 'running'}
    />
  )
}

function timestamp(value: number | undefined, t: Translate): string {
  if (!value) return t('common.unknown')
  return `${formatDayLabel(value)} ${formatClock(value)}`
}

/**
 * 项目主页。
 *
 * 概览回答「这个项目是什么、最近在做什么」；规则页展示运行时真正会注入的
 * AGENTS.md；统计页按需聚合最近会话的 turn；设置页放项目级工具默认值与
 * 重命名 / 移除。项目页是路由栈的根页，没有返回键。
 */
export function ProjectHome({
  project,
  info,
  rules,
  rulesLoading,
  stats,
  statsLoading,
  tools,
  toolsLoading,
  bot,
  botInstructions,
  defaultModelLabel,
  sessionCount,
  messageCount,
  lastActiveAt,
  tab,
  onTabChange,
  onStartSession,
  onSelectSession,
  onOpenSession,
  onOpenBot,
  onRename,
  onDelete,
  onToggleMemory,
  onToggleTool,
  onRevealPath,
  onCopy,
  onRefreshStats,
}: ProjectHomeProps) {
  const { t, tn } = useI18n()
  const [name, setName] = useState(info?.name ?? project.name)
  const [saving, setSaving] = useState(false)
  const [confirmDelete, setConfirmDelete] = useState(false)

  useEffect(() => {
    setName(info?.name ?? project.name)
  }, [info?.name, project.name])

  const enabledTools = useMemo(
    () => tools.filter((tool) => tool.enabled).length,
    [tools],
  )
  const statsUsage = stats?.usage ?? {
    inputTokens: 0,
    outputTokens: 0,
    cachedInputTokens: 0,
    reasoningTokens: 0,
  }
  const statsTotal = usageTotal(statsUsage)
  const activityMax = Math.max(
    1,
    ...(stats?.activity.map((item) => item.count) ?? [1]),
  )
  const trimmedName = name.trim()
  const canSave =
    trimmedName.length > 0 && trimmedName !== (info?.name ?? project.name)
  const tabs = TABS.map((tab) => ({
    id: tab.id,
    label: t(tab.label),
  }))

  const saveName = async () => {
    if (!canSave || saving) {
      return
    }
    setSaving(true)
    try {
      await onRename(trimmedName)
    } catch {
      // store 已通过 toast 提示；输入保持原样，用户可以直接重试。
    } finally {
      setSaving(false)
    }
  }

  return (
    <DetailPage
      showHeader={false}
      title={project.name}
      subtitle={project.path}
      tabs={tabs}
      activeTab={tab}
      onTabChange={(id) => onTabChange(id as ProjectHomeTab)}
      onBack={() => undefined}
    >
      <div key={tab} className={styles.body}>
        {tab === 'overview' ? (
          <>
            <header className={styles.hero}>
              <Avatar id={project.id} name={project.name} size={46} />
              <div className={styles.heroText}>
                <h2 className={styles.heroTitle}>
                  {info?.name ?? project.name}
                </h2>
                <p className={styles.heroPath}>
                  {project.path ?? t('project.unboundPath')}
                </p>
                <p className={styles.heroMeta}>
                  {bot ? bot.name : t('project.unboundAgent')}
                  <span className={styles.dotSeparator}>·</span>
                  {info?.createdAt
                    ? t('project.createdAt', {
                        date: formatDayLabel(info.createdAt),
                      })
                    : t('project.loadingProjectInfo')}
                </p>
              </div>
              <div className={styles.heroActions}>
                <button
                  type="button"
                  className={styles.primary}
                  onClick={onStartSession}
                >
                  <PlusIcon size={13} />
                  {t('project.startSession')}
                </button>
                {project.path ? (
                  <button
                    type="button"
                    className={styles.secondary}
                    onClick={() => onRevealPath(project.path!)}
                  >
                    <FolderIcon size={13} />
                    {t('project.openDirectory')}
                  </button>
                ) : null}
              </div>
            </header>

            <MetricStrip
              items={[
                { label: t('common.session'), value: sessionCount },
                { label: t('common.message'), value: messageCount },
                {
                  label: t('project.recentActivity'),
                  value: lastActiveAt ? formatRelativeTime(lastActiveAt) : '—',
                },
                {
                  label: 'Token',
                  value: stats ? formatTokens(statsTotal) : '—',
                  hint: stats
                    ? tn('common.turns', stats.turns)
                    : t('project.activityHint'),
                },
              ]}
            />

            <section className={styles.section}>
              <div className={styles.sectionHead}>
                <h3 className={styles.sectionTitle}>{t('project.context')}</h3>
                <span className={styles.sectionMeta}>
                  {t('project.contextHint')}
                </span>
              </div>
              <div className={styles.contextGrid}>
                <button
                  type="button"
                  className={styles.contextCard}
                  onClick={() => onTabChange('rules')}
                >
                  <span className={styles.contextIcon}>
                    <FileIcon size={14} />
                  </span>
                  <span className={styles.contextText}>
                    <span className={styles.contextLabel}>
                      {t('project.rulesContext')}
                    </span>
                    <span className={styles.contextTitle}>
                      {rulesLoading
                        ? t('project.reading')
                        : rules
                          ? rules.source
                          : t('project.noAgentsFile')}
                    </span>
                    <span className={styles.contextBody}>
                      {rules
                        ? excerpt(rules.text)
                        : t('project.rulesCreateHint')}
                    </span>
                  </span>
                  <ChevronRightIcon size={12} className={styles.contextArrow} />
                </button>

                <button
                  type="button"
                  className={styles.contextCard}
                  onClick={() => bot && onOpenBot?.(bot.id)}
                  disabled={!bot}
                >
                  <span className={styles.contextIcon}>
                    <SparkIcon size={14} />
                  </span>
                  <span className={styles.contextText}>
                    <span className={styles.contextLabel}>
                      {t('project.projectAgent')}
                    </span>
                    <span className={styles.contextTitle}>
                      {bot?.name ?? t('project.noBotBound')}
                    </span>
                    <span className={styles.contextBody}>
                      {botInstructions
                        ? excerpt(botInstructions)
                        : bot
                          ? t('project.botNoInstructions')
                          : t('project.botBindHint')}
                    </span>
                  </span>
                  {bot ? (
                    <ChevronRightIcon
                      size={12}
                      className={styles.contextArrow}
                    />
                  ) : null}
                </button>
              </div>
            </section>

            <section className={styles.section}>
              <div className={styles.sectionHead}>
                <h3 className={styles.sectionTitle}>
                  {t('project.recentSessions')}
                </h3>
                <span className={styles.sectionMeta}>
                  {tn('common.sessions', sessionCount)}
                </span>
              </div>
              {project.sessions.length === 0 ? (
                <EmptyState
                  compact
                  title={t('project.noSessionsTitle')}
                  description={t('project.noSessionsDescription')}
                  action={
                    <button
                      type="button"
                      className={styles.emptyAction}
                      onClick={onStartSession}
                    >
                      {t('project.startSession')}
                    </button>
                  }
                />
              ) : (
                <div className={styles.sessionList}>
                  {project.sessions.slice(0, 6).map((session) => (
                    <button
                      key={session.id}
                      type="button"
                      className={styles.sessionRow}
                      onClick={() => onSelectSession(session)}
                    >
                      <span className={styles.sessionDot}>
                        {sessionDot(session, t)}
                      </span>
                      <span className={styles.sessionText}>
                        <span className={styles.sessionTitle}>
                          {session.title || t('project.untitledSession')}
                        </span>
                        {session.preview ? (
                          <span className={styles.sessionPreview}>
                            {session.preview}
                          </span>
                        ) : null}
                      </span>
                      {session.timestamp ? (
                        <span className={styles.sessionTime}>
                          {formatRelativeTime(session.timestamp)}
                        </span>
                      ) : null}
                    </button>
                  ))}
                </div>
              )}
            </section>
          </>
        ) : null}

        {tab === 'rules' ? (
          <>
            <div className={styles.sectionHead}>
              <div>
                <h3 className={styles.sectionTitle}>
                  {t('project.rulesContext')}
                </h3>
                <p className={styles.sectionDescription}>
                  {t('project.rulesDescription')}
                </p>
              </div>
              <span className={styles.sectionMeta}>
                {rules ? rules.source : t('project.notFound')}
              </span>
            </div>

            {rulesLoading ? (
              <div className={styles.rulesSkeleton} aria-busy="true">
                <span />
                <span />
                <span />
                <span />
              </div>
            ) : rules ? (
              <div className={styles.rulesCard}>
                <div className={styles.rulesHead}>
                  <span className={styles.rulesIcon}>
                    <FileIcon size={14} />
                  </span>
                  <div className={styles.rulesHeadText}>
                    <span className={styles.rulesSource}>{rules.source}</span>
                    <span className={styles.rulesPath}>{rules.path}</span>
                  </div>
                  <button
                    type="button"
                    className={styles.iconAction}
                    aria-label={t('project.copyRulesPath')}
                    title={t('project.copyRulesPath')}
                    onClick={() => onCopy(rules.path)}
                  >
                    <CopyIcon size={13} />
                  </button>
                  <button
                    type="button"
                    className={styles.iconAction}
                    aria-label={t('project.revealInFileManager')}
                    title={t('project.revealInFileManager')}
                    onClick={() => onRevealPath(rules.path)}
                  >
                    <ExternalIcon size={13} />
                  </button>
                </div>
                {rules.truncated ? (
                  <p className={styles.truncated}>
                    {t('project.rulesTruncated')}
                  </p>
                ) : null}
                <div className={styles.rulesContent}>
                  <Markdown>{rules.text}</Markdown>
                </div>
              </div>
            ) : (
              <EmptyState
                compact
                title={t('project.noRulesTitle')}
                description={t('project.noRulesDescription')}
                action={
                  project.path ? (
                    <button
                      type="button"
                      className={styles.emptyAction}
                      onClick={() => onCopy(`${project.path}/AGENTS.md`)}
                    >
                      {t('project.copyTargetPath')}
                    </button>
                  ) : undefined
                }
              />
            )}

            <section className={styles.section}>
              <div className={styles.sectionHead}>
                <h3 className={styles.sectionTitle}>
                  {t('project.botInstructions')}
                </h3>
                <span className={styles.sectionMeta}>
                  {bot?.name ?? t('bot.notBound')}
                </span>
              </div>
              {botInstructions ? (
                <div className={styles.instructions}>{botInstructions}</div>
              ) : (
                <p className={styles.footnote}>
                  {bot
                    ? t('project.botNoInstructions')
                    : t('project.noBotRulesHint')}
                </p>
              )}
            </section>
          </>
        ) : null}

        {tab === 'stats' ? (
          <>
            <div className={styles.sectionHead}>
              <div>
                <h3 className={styles.sectionTitle}>{t('project.stats')}</h3>
                <p className={styles.sectionDescription}>
                  {t('project.statsDescription')}
                </p>
              </div>
              <button
                type="button"
                className={styles.refresh}
                onClick={onRefreshStats}
                disabled={statsLoading}
              >
                <RefreshIcon size={12} />
                {statsLoading ? t('project.refreshing') : t('project.refresh')}
              </button>
            </div>

            {statsLoading && !stats ? (
              <div className={styles.statsSkeleton} aria-busy="true">
                <div className={styles.statsSkeletonMetrics}>
                  {['sessions', 'messages', 'turns', 'tokens'].map((key) => (
                    <span key={key} />
                  ))}
                </div>
                <span className={styles.statsSkeletonBar} />
                <span className={styles.statsSkeletonChart} />
              </div>
            ) : !stats ? (
              <EmptyState
                compact
                title={t('project.noStatsTitle')}
                description={t('project.noStatsDescription')}
              />
            ) : (
              <>
                <MetricStrip
                  items={[
                    { label: t('common.session'), value: stats.sessions },
                    { label: t('common.message'), value: stats.messages },
                    { label: t('project.turns'), value: stats.turns },
                    {
                      label: 'Token',
                      value: formatTokens(statsTotal),
                      hint: t('project.inputOutput'),
                    },
                  ]}
                />

                <section className={styles.section}>
                  <div className={styles.sectionHead}>
                    <h3 className={styles.sectionTitle}>
                      {t('project.usageBreakdown')}
                    </h3>
                    <span className={styles.sectionMeta}>
                      {t('project.activeSessions', {
                        count: stats.activeSessions,
                      })}
                    </span>
                  </div>
                  <UsageMeter usage={statsUsage} />
                </section>

                <section className={styles.section}>
                  <div className={styles.sectionHead}>
                    <h3 className={styles.sectionTitle}>
                      {t('project.last14Days')}
                    </h3>
                    <span className={styles.sectionMeta}>
                      {t('project.byTurnStart')}
                    </span>
                  </div>
                  <div className={styles.chart}>
                    <div className={styles.chartBars}>
                      {stats.activity.map((item, index) => (
                        <span
                          key={item.day}
                          className={styles.chartBar}
                          style={
                            {
                              '--h': `${Math.max(3, (item.count / activityMax) * 100)}%`,
                              '--i': index,
                            } as CSSProperties
                          }
                          title={t('project.chartBarTitle', {
                            day: item.day,
                            turns: tn('common.turns', item.count),
                          })}
                        >
                          <span className={styles.chartFill} />
                        </span>
                      ))}
                    </div>
                    <div className={styles.chartLabels}>
                      <span>{stats.activity[0]?.day ?? ''}</span>
                      <span>{stats.activity[6]?.day ?? ''}</span>
                      <span>
                        {stats.activity[stats.activity.length - 1]?.day ?? ''}
                      </span>
                    </div>
                  </div>
                </section>

                <section className={styles.section}>
                  <div className={styles.sectionHead}>
                    <h3 className={styles.sectionTitle}>
                      {t('project.sessionRanking')}
                    </h3>
                    <span className={styles.sectionMeta}>
                      {t('project.sampledSessions', {
                        count: stats.sampledSessions,
                      })}
                    </span>
                  </div>
                  {stats.topSessions.length === 0 ? (
                    <p className={styles.footnote}>
                      {t('project.noTurnUsage')}
                    </p>
                  ) : (
                    <div className={styles.sessionList}>
                      {stats.topSessions.map((item, index) => {
                        const maxTokens = Math.max(
                          1,
                          ...stats.topSessions.map((entry) => entry.tokens),
                        )
                        return (
                          <button
                            key={item.id}
                            type="button"
                            className={styles.statRow}
                            onClick={() => onOpenSession(item.id)}
                          >
                            <span className={styles.rank}>{index + 1}</span>
                            <span className={styles.sessionText}>
                              <span className={styles.sessionTitle}>
                                {item.title || t('project.untitledSession')}
                              </span>
                              <span className={styles.statTrack}>
                                <span
                                  className={styles.statFill}
                                  style={{
                                    width: `${Math.max(4, (item.tokens / maxTokens) * 100)}%`,
                                  }}
                                />
                              </span>
                            </span>
                            <span className={styles.statValue}>
                              {tn('common.turns', item.turns)}
                              <span>{formatTokens(item.tokens)} tok</span>
                            </span>
                          </button>
                        )
                      })}
                    </div>
                  )}
                </section>

                <p className={styles.footnote}>
                  {stats.partial
                    ? t('project.statsPartial')
                    : t('project.statsComplete')}
                </p>
              </>
            )}
          </>
        ) : null}

        {tab === 'settings' ? (
          <>
            <section className={styles.section}>
              <div className={styles.sectionHead}>
                <h3 className={styles.sectionTitle}>{t('common.name')}</h3>
                <span className={styles.sectionMeta}>
                  {t('project.displayNameHint')}
                </span>
              </div>
              <div className={styles.nameEditor}>
                <TextField
                  value={name}
                  onChange={setName}
                  placeholder={t('project.projectNamePlaceholder')}
                  maxLength={80}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') {
                      event.preventDefault()
                      void saveName()
                    }
                  }}
                />
                <Button
                  tone="primary"
                  disabled={!canSave || saving}
                  onClick={() => void saveName()}
                >
                  {saving ? t('project.saving') : t('common.save')}
                </Button>
              </div>
            </section>

            <section className={styles.section}>
              <div className={styles.sectionHead}>
                <h3 className={styles.sectionTitle}>
                  {t('project.projectAgent')}
                </h3>
                <span className={styles.sectionMeta}>
                  {bot?.role ?? t('project.inheritBotConfig')}
                </span>
              </div>
              <div className={styles.card}>
                <div className={styles.settingRow}>
                  <div className={styles.settingText}>
                    <span className={styles.settingTitle}>
                      {bot?.name ?? t('project.noBotBound')}
                    </span>
                    <span className={styles.settingHint}>
                      {t('project.botInheritHint')}
                    </span>
                  </div>
                  {bot ? (
                    <button
                      type="button"
                      className={styles.manage}
                      onClick={() => onOpenBot?.(bot.id)}
                    >
                      {t('project.openProfile')}
                      <ChevronRightIcon size={12} />
                    </button>
                  ) : null}
                </div>
                <div className={styles.settingRow}>
                  <div className={styles.settingText}>
                    <span className={styles.settingTitle}>
                      {t('project.defaultModel')}
                    </span>
                    <span className={styles.settingHint}>
                      {t('project.defaultModelHint')}
                    </span>
                  </div>
                  <span className={styles.settingValue}>
                    {defaultModelLabel ?? t('project.runtimeDefault')}
                  </span>
                </div>
                <div className={styles.settingRow}>
                  <div className={styles.settingText}>
                    <span className={styles.settingTitle}>
                      {t('project.memoryEnabledLabel')}
                    </span>
                    <span className={styles.settingHint}>
                      {t('project.memoryEnabledHint')}
                    </span>
                  </div>
                  <Switch
                    checked={project.memoryEnabled ?? false}
                    onChange={(enabled) => void onToggleMemory?.(enabled)}
                    disabled={!onToggleMemory}
                    label={t('project.memoryEnabledLabel')}
                  />
                </div>
                <div className={styles.settingRow}>
                  <div className={styles.settingText}>
                    <span className={styles.settingTitle}>
                      {t('project.memoryBudgetLabel')}
                    </span>
                    <span className={styles.settingHint}>
                      {t('project.memoryBudgetHint')}
                    </span>
                  </div>
                  <span className={styles.settingValue}>
                    {info
                      ? t('project.memoryBudget', {
                          docs: info.memoryMaxDocs,
                          tokens: formatTokens(info.memoryInjectBudgetTokens),
                        })
                      : '—'}
                  </span>
                </div>
                <div className={styles.settingRow}>
                  <div className={styles.settingText}>
                    <span className={styles.settingTitle}>
                      {t('project.createdAtLabel')}
                    </span>
                    <span className={styles.settingHint}>
                      {t('project.createdAtHint')}
                    </span>
                  </div>
                  <span className={styles.settingValue}>
                    {timestamp(info?.createdAt, t)}
                  </span>
                </div>
              </div>
            </section>

            <section className={styles.section}>
              <div className={styles.sectionHead}>
                <div>
                  <h3 className={styles.sectionTitle}>
                    {t('project.toolDefaults')}
                  </h3>
                  <p className={styles.sectionDescription}>
                    {t('project.toolDefaultsHint')}
                  </p>
                </div>
                <span className={styles.sectionMeta}>
                  {enabledTools} / {tools.length}
                </span>
              </div>
              <ToolList
                tools={tools}
                loading={toolsLoading}
                onToggle={onToggleTool}
                emptyTitle={t('project.noConfigurableTools')}
                emptyDescription={t('project.noToolsRegistered')}
              />
            </section>

            <section className={styles.section}>
              <div className={styles.sectionHead}>
                <h3 className={styles.sectionTitle}>
                  {t('project.directory')}
                </h3>
              </div>
              <div className={styles.card}>
                <div className={styles.settingRow}>
                  <div className={styles.settingText}>
                    <span className={styles.settingTitle}>
                      {t('project.projectRoot')}
                    </span>
                    <span className={styles.settingHint}>
                      {project.path ?? t('bot.notBound')}
                    </span>
                  </div>
                  <button
                    type="button"
                    className={styles.manage}
                    onClick={() => project.path && onRevealPath(project.path)}
                    disabled={!project.path}
                  >
                    <FolderIcon size={12} />
                    {t('common.open')}
                  </button>
                </div>
              </div>
            </section>

            <section className={styles.danger}>
              <div className={styles.settingText}>
                <span className={styles.settingTitle}>
                  {t('project.removeFromWorkspace')}
                </span>
                <span className={styles.settingHint}>
                  {t('project.removeFromWorkspaceHint')}
                </span>
              </div>
              <button
                type="button"
                className={styles.dangerButton}
                onClick={() => setConfirmDelete(true)}
              >
                {t('project.removeProject')}
              </button>
            </section>
          </>
        ) : null}
      </div>

      <ConfirmDialog
        open={confirmDelete}
        title={t('project.removeProject')}
        description={t('project.removeConfirmDescription', {
          name: project.name,
        })}
        confirmLabel={t('common.remove')}
        danger
        onClose={() => setConfirmDelete(false)}
        onConfirm={async () => {
          await onDelete()
        }}
      />
    </DetailPage>
  )
}
