import type { CSSProperties, ReactNode } from 'react'
import { useRef, useState } from 'react'
import { ChevronRightIcon, ClockIcon, CopyIcon } from '../../icons'
import { t as translate, useI18n } from '../../i18n'
import type {
  AvatarView,
  SessionInfoView,
  SessionModeView,
  SessionTurnStatusView,
  SessionTurnToolView,
  SessionTurnView,
  ToolInfoView,
} from '../../model'
import {
  formatClock,
  formatDayLabel,
  formatDuration,
  formatTokens,
} from '../../utils/format'
import { Avatar } from '../Avatar/Avatar'
import { DetailPage } from '../DetailPage/DetailPage'
import { EmptyState } from '../EmptyState/EmptyState'
import { MetricStrip } from '../MetricStrip/MetricStrip'
import { StatusPill } from '../StatusPill/StatusPill'
import { SegmentedControl } from '../settings/SegmentedControl'
import { Switch } from '../Switch/Switch'
import { ToolList } from '../ToolList/ToolList'
import { UsageMeter, usageTotal } from '../UsageMeter/UsageMeter'
import styles from './SessionHome.module.css'

export type SessionHomeTab = 'overview' | 'turns' | 'tools' | 'settings'

export interface SessionHomeProps {
  info: SessionInfoView
  tab: SessionHomeTab
  onTabChange: (tab: SessionHomeTab) => void
  onBack: () => void
  turns: SessionTurnView[]
  turnsLoading: boolean
  tools: ToolInfoView[]
  toolsLoading: boolean
  avatarId?: string
  avatarName?: string
  avatar?: AvatarView
  settingsDisabled?: boolean
  onModeChange: (mode: SessionModeView) => void
  onPlanningChange: (planning: boolean) => void
  onToggleTool?: (name: string, enabled: boolean) => void
  /** 系统提示词正文；由宿主在首次展开时懒加载。 */
  systemPrompt?: string
  systemPromptLoading?: boolean
  onSystemPromptRequest?: () => void
  onCopy?: (text: string) => void
  onOpenProject?: (projectId: string) => void
  onOpenBot?: (botId: string) => void
  className?: string
}

const MODE_VALUES: SessionModeView[] = ['confirm', 'autonomous', 'full_access']

// 仅保存键名与色调；文案在组件内按当前语言取，避免在模块加载时固化。
const MODE_OPTION_KEYS = {
  confirm: 'session.modeConfirm',
  autonomous: 'session.modeAutonomous',
  full_access: 'session.modeFullAccess',
} as const

const MODE_KEYS = {
  confirm: 'session.modeConfirm',
  autonomous: 'session.modeAutonomousFull',
  full_access: 'session.modeFullAccess',
} as const

const PURPOSE_KEYS = {
  general: 'session.purposeGeneral',
  run: 'session.purposeRun',
  explore: 'session.purposeExplore',
} as const

const STATUS_TONE: Record<
  NonNullable<SessionInfoView['status']>,
  'success' | 'warning' | 'danger' | 'neutral' | 'muted'
> = {
  idle: 'muted',
  running: 'success',
  waiting: 'warning',
  error: 'danger',
}

const STATUS_KEYS = {
  idle: 'session.statusIdle',
  running: 'session.statusRunning',
  waiting: 'session.statusWaiting',
  error: 'session.statusError',
} as const

const TURN_STATUS_TONE: Record<SessionTurnStatusView, string> = {
  running: 'running',
  completed: 'completed',
  cancelled: 'muted',
  max_steps: 'warning',
  failed: 'failed',
  interrupted: 'muted',
}

const TURN_STATUS_KEYS = {
  running: 'session.turnRunning',
  completed: 'session.turnCompleted',
  cancelled: 'session.turnCancelled',
  max_steps: 'session.turnMaxSteps',
  failed: 'session.turnFailed',
  interrupted: 'session.turnInterrupted',
} as const

function timestamp(value?: number): string {
  if (!value) return translate('common.unknown')
  return `${formatDayLabel(value)} ${formatClock(value)}`
}

function originLabel(info: SessionInfoView): string {
  return [info.projectName, info.botName].filter(Boolean).join(' · ')
}

function totalUsage(turns: SessionTurnView[]) {
  return turns.reduce(
    (total, turn) => ({
      inputTokens: total.inputTokens + turn.usage.inputTokens,
      outputTokens: total.outputTokens + turn.usage.outputTokens,
      cachedInputTokens: total.cachedInputTokens + turn.usage.cachedInputTokens,
      reasoningTokens: total.reasoningTokens + turn.usage.reasoningTokens,
    }),
    {
      inputTokens: 0,
      outputTokens: 0,
      cachedInputTokens: 0,
      reasoningTokens: 0,
    },
  )
}

interface RowProps {
  label: string
  children: ReactNode
  copy?: string
  onCopy?: (text: string) => void
  mono?: boolean
  muted?: boolean
}

function Row({ label, children, copy, onCopy, mono, muted }: RowProps) {
  const { t } = useI18n()
  return (
    <div className={styles.row}>
      <span className={styles.rowLabel}>{label}</span>
      <span
        className={[
          styles.rowValue,
          mono ? styles.mono : '',
          muted ? styles.muted : '',
        ]
          .filter(Boolean)
          .join(' ')}
      >
        {children}
      </span>
      {copy && onCopy ? (
        <button
          type="button"
          className={styles.copy}
          aria-label={t('session.copyField', { field: label })}
          title={t('session.copyField', { field: label })}
          onClick={() => onCopy(copy)}
        >
          <CopyIcon size={12} />
        </button>
      ) : null}
    </div>
  )
}

interface SystemPromptSectionProps {
  prompt?: string
  loading?: boolean
  onRequest?: () => void
}

/**
 * 系统提示词卡片。
 *
 * 折叠时不触发加载；首次展开才通知宿主取一次，之后重复展开不再请求。
 */
function SystemPromptSection({
  prompt,
  loading,
  onRequest,
}: SystemPromptSectionProps) {
  const { t } = useI18n()
  const [open, setOpen] = useState(false)
  const requested = useRef(false)

  const toggle = () => {
    const next = !open
    setOpen(next)
    if (next && !requested.current) {
      requested.current = true
      onRequest?.()
    }
  }

  return (
    <section className={styles.prompt}>
      <button
        type="button"
        className={styles.promptHead}
        aria-expanded={open}
        onClick={toggle}
      >
        <span className={styles.promptTitle}>{t('session.systemPrompt')}</span>
        <span className={styles.promptHint}>
          {t('session.systemPromptHint')}
        </span>
        <ChevronRightIcon
          size={12}
          className={styles.chevron}
          data-open={open ? 'true' : undefined}
        />
      </button>
      <div
        className={styles.promptDetail}
        data-open={open ? 'true' : undefined}
        aria-hidden={!open}
        inert={!open}
      >
        <div className={styles.promptDetailInner}>
          {loading ? (
            <p className={styles.promptNote}>
              {t('session.systemPromptLoading')}
            </p>
          ) : prompt ? (
            <pre className={styles.promptText}>{prompt}</pre>
          ) : (
            <p className={styles.promptNote}>
              {t('session.systemPromptEmpty')}
            </p>
          )}
        </div>
      </div>
    </section>
  )
}

interface ToolCallRowProps {
  call: SessionTurnToolView
}

/** 单个工具调用；输入 / 输出可独立展开，不影响外层 turn。 */
function ToolCallRow({ call }: ToolCallRowProps) {
  const { t } = useI18n()
  const [open, setOpen] = useState(false)
  const hasInput = Boolean(call.input)
  const hasOutput = Boolean(call.output)
  const expandable = hasInput || hasOutput

  const content = (
    <>
      <span className={styles.callDot} aria-hidden="true" />
      <span className={styles.callName}>{call.name}</span>
      <span className={styles.callSummary}>
        {call.summary || t('session.noArgSummary')}
      </span>
      {call.durationMs !== undefined ? (
        <span className={styles.callDuration}>
          {formatDuration(call.durationMs)}
        </span>
      ) : null}
      {expandable ? (
        <ChevronRightIcon
          size={11}
          className={styles.callChevron}
          data-open={open ? 'true' : undefined}
        />
      ) : null}
    </>
  )

  return (
    <div
      className={styles.turnCall}
      data-error={call.error ? 'true' : undefined}
    >
      {expandable ? (
        <button
          type="button"
          className={styles.callHead}
          aria-expanded={open}
          onClick={(event) => {
            // 避免冒泡到外层 turn 的展开按钮。
            event.stopPropagation()
            setOpen((value) => !value)
          }}
        >
          {content}
        </button>
      ) : (
        <div className={styles.callHead}>{content}</div>
      )}

      {expandable && open ? (
        <div className={styles.callDetail}>
          {hasInput ? (
            <div className={styles.callBlock}>
              <span className={styles.callLabel}>{t('session.toolInput')}</span>
              <pre className={styles.callPre}>{call.input}</pre>
            </div>
          ) : null}
          <div className={styles.callBlock}>
            <span className={styles.callLabel}>{t('session.toolResult')}</span>
            {hasOutput ? (
              <pre className={styles.callPre}>{call.output}</pre>
            ) : (
              <p className={styles.callNoOutput}>
                {t('session.toolNoOutput')}
              </p>
            )}
          </div>
        </div>
      ) : null}
    </div>
  )
}

interface TurnRowProps {
  turn: SessionTurnView
  index: number
  onCopy?: (text: string) => void
}

function TurnRow({ turn, index, onCopy }: TurnRowProps) {
  const { t, tn } = useI18n()
  const [open, setOpen] = useState(false)
  const status = {
    label: t(TURN_STATUS_KEYS[turn.status]),
    tone: TURN_STATUS_TONE[turn.status],
  }
  const total = usageTotal(turn.usage)
  const duration = turn.finishedAt
    ? Math.max(0, turn.finishedAt - turn.startedAt)
    : undefined
  const toolCount = turn.tools.length
  const hasBrief = Boolean(turn.prompt || turn.reply)

  return (
    <li
      className={styles.turn}
      data-status={status.tone}
      style={{ '--i': index } as CSSProperties}
    >
      <span className={styles.rail} aria-hidden="true" />
      <span className={styles.dot} aria-hidden="true" />

      <button
        type="button"
        className={styles.turnHead}
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        <span className={styles.turnHeadRow}>
          <span className={styles.turnSeq}>#{turn.seq}</span>
          <span className={styles.turnTime}>{formatClock(turn.startedAt)}</span>
          <span className={styles.turnStatus}>{status.label}</span>
          <span className={styles.turnSpacer} />
          {toolCount > 0 ? (
            <span className={styles.turnMeta}>
              {tn('common.toolsCount', toolCount)}
            </span>
          ) : null}
          <span className={styles.turnTokens}>{formatTokens(total)} tok</span>
          <span className={styles.turnDuration}>{formatDuration(duration)}</span>
          <ChevronRightIcon
            size={12}
            className={styles.chevron}
            data-open={open ? 'true' : undefined}
          />
        </span>

        {hasBrief ? (
          <span className={styles.turnBrief}>
            {turn.prompt ? (
              <span className={styles.briefLine}>
                <span className={styles.briefGlyph} aria-hidden="true">
                  ›
                </span>
                <span className={styles.briefText}>{turn.prompt}</span>
              </span>
            ) : null}
            {turn.reply ? (
              <span className={styles.briefLine}>
                <span className={styles.briefGlyph} aria-hidden="true">
                  ↳
                </span>
                <span className={styles.briefText}>{turn.reply}</span>
              </span>
            ) : null}
          </span>
        ) : null}
      </button>

      <div
        className={styles.turnDetail}
        data-open={open ? 'true' : undefined}
        aria-hidden={!open}
        inert={!open}
      >
        <div className={styles.turnDetailInner}>
          <div className={styles.usageGrid}>
            <div>
              <span>{t('common.input')}</span>
              <strong>{turn.usage.inputTokens.toLocaleString()}</strong>
            </div>
            <div>
              <span>{t('common.output')}</span>
              <strong>{turn.usage.outputTokens.toLocaleString()}</strong>
            </div>
            <div>
              <span>{t('session.cached')}</span>
              <strong>{turn.usage.cachedInputTokens.toLocaleString()}</strong>
            </div>
            <div>
              <span>{t('session.reasoning')}</span>
              <strong>{turn.usage.reasoningTokens.toLocaleString()}</strong>
            </div>
          </div>

          <div className={styles.turnMessages}>
            {turn.prompt ? (
              <div className={styles.turnMessage} data-role="prompt">
                <span className={styles.messageGlyph} aria-hidden="true">
                  ›
                </span>
                <span className={styles.messageText}>{turn.prompt}</span>
              </div>
            ) : null}
            {turn.reply ? (
              <div className={styles.turnMessage} data-role="reply">
                <span className={styles.messageGlyph} aria-hidden="true">
                  ↳
                </span>
                <span className={styles.messageText}>{turn.reply}</span>
              </div>
            ) : null}
            {!turn.prompt && !turn.reply ? (
              <p className={styles.turnEmpty}>{t('session.turnBriefEmpty')}</p>
            ) : null}
          </div>

          {turn.error ? <p className={styles.turnError}>{turn.error}</p> : null}

          {turn.tools.length > 0 ? (
            <div className={styles.turnCalls}>
              {turn.tools.map((call) => (
                <ToolCallRow key={call.id} call={call} />
              ))}
            </div>
          ) : (
            <p className={styles.turnEmpty}>{t('session.noToolCallsThisTurn')}</p>
          )}

          <button
            type="button"
            className={styles.copyTurn}
            onClick={() => onCopy?.(turn.id)}
            disabled={!onCopy}
          >
            <CopyIcon size={11} />
            {t('session.copyTurnId')}
          </button>
        </div>
      </div>
    </li>
  )
}

/**
 * 会话主页。
 *
 * 概览回答「这是什么会话、花了多少」；轨迹按 turn 列出调用与 token；工具页
 * 展示下一轮真正生效的工具集合；设置页放执行模式与计划开关。页面自身不画
 * 头部，身份栏由路由栈的胶囊提供。
 */
export function SessionHome({
  info,
  tab,
  onTabChange,
  onBack,
  turns,
  turnsLoading,
  tools,
  toolsLoading,
  avatarId,
  avatarName,
  avatar,
  settingsDisabled = false,
  onModeChange,
  onPlanningChange,
  onToggleTool,
  systemPrompt,
  systemPromptLoading,
  onSystemPromptRequest,
  onCopy,
  onOpenProject,
  onOpenBot,
  className,
}: SessionHomeProps) {
  const { t, tn } = useI18n()
  const tabs = [
    { id: 'overview', label: t('session.tabOverview') },
    { id: 'turns', label: t('session.tabTurns') },
    { id: 'tools', label: t('session.tabTools') },
    { id: 'settings', label: t('session.tabSettings') },
  ]
  const modeOptions: Array<{ value: SessionModeView; label: string }> =
    MODE_VALUES.map((value) => ({
      value,
      label: t(MODE_OPTION_KEYS[value]),
    }))
  const modeLabel = t(MODE_KEYS[info.mode])
  const purposeLabel = t(PURPOSE_KEYS[info.purpose])
  const usage = totalUsage(turns)
  const total = usageTotal(usage)
  const capped = turns.length >= 200
  const origin = originLabel(info)
  const status = info.status
    ? { label: t(STATUS_KEYS[info.status]), tone: STATUS_TONE[info.status] }
    : undefined
  const allowed = (info.toolAllow ?? []).filter(
    (name) => !info.toolDeny.includes(name),
  )
  const effectiveCount = tools.filter((tool) => tool.enabled).length

  return (
    <DetailPage
      showHeader={false}
      title={info.title || avatarName || t('common.session')}
      subtitle={origin || t('session.freeSession')}
      tabs={tabs}
      activeTab={tab}
      onTabChange={(id) => onTabChange(id as SessionHomeTab)}
      onBack={onBack}
      className={className}
    >
      <div key={tab} className={styles.body}>
        {tab === 'overview' ? (
          <>
            <header className={styles.hero}>
              <Avatar
                id={avatarId ?? info.botId ?? info.id}
                name={avatarName ?? info.botName ?? info.title}
                imageUrl={avatar?.imageUrl}
                emoji={avatar?.emoji}
                color={avatar?.color}
                shape={avatar?.shape}
                eye={avatar?.eye}
                size={44}
              />
              <div className={styles.heroText}>
                <h2 className={styles.heroTitle}>
                  {info.title || avatarName || t('session.untitledSession')}
                </h2>
                <p className={styles.heroMeta}>
                  {origin || t('session.freeSession')}
                  {status ? (
                    <>
                      <span className={styles.dotSeparator}>·</span>
                      <StatusPill label={status.label} tone={status.tone} dot />
                    </>
                  ) : null}
                </p>
              </div>
              <span className={styles.heroCreated}>
                <ClockIcon size={12} />
                {timestamp(info.createdAt)}
              </span>
            </header>

            <MetricStrip
              items={[
                {
                  label: t('common.createdAt'),
                  value: info.createdAt ? formatDayLabel(info.createdAt) : '—',
                  hint: info.createdAt
                    ? formatClock(info.createdAt)
                    : undefined,
                },
                {
                  label: t('common.message'),
                  value: info.messageCount ?? '—',
                  hint: info.messageCount
                    ? t('session.messagesPersisted')
                    : undefined,
                },
                {
                  label: t('session.turns'),
                  value: turnsLoading ? '—' : String(turns.length),
                  hint: turnsLoading
                    ? t('common.loading')
                    : capped
                      ? t('session.recentTurns')
                      : t('session.allTurns'),
                },
                {
                  label: 'Token',
                  value: turnsLoading ? '—' : formatTokens(total),
                  hint: turnsLoading
                    ? t('common.loading')
                    : capped
                      ? t('session.recentTurns')
                      : t('session.inputPlusOutput'),
                },
              ]}
            />

            <section className={styles.section}>
              <div className={styles.sectionHead}>
                <h3 className={styles.sectionTitle}>{t('session.usage')}</h3>
                <span className={styles.sectionMeta}>
                  {turnsLoading
                    ? t('session.readingTurns')
                    : tn('common.turns', turns.length)}
                </span>
              </div>
              {turnsLoading ? (
                <div className={styles.usageSkeleton} aria-busy="true">
                  <span />
                  <span />
                  <span />
                </div>
              ) : (
                <UsageMeter usage={usage} />
              )}
            </section>

            <section className={styles.section}>
              <div className={styles.sectionHead}>
                <h3 className={styles.sectionTitle}>
                  {t('session.ownershipAndRuntime')}
                </h3>
                <span className={styles.sectionMeta}>{info.id}</span>
              </div>
              <div className={styles.card}>
                <Row label={t('common.project')} muted={!info.projectName}>
                  {info.projectId && onOpenProject ? (
                    <button
                      type="button"
                      className={styles.link}
                      onClick={() => onOpenProject(info.projectId!)}
                    >
                      {info.projectName ?? info.projectId}
                    </button>
                  ) : (
                    (info.projectName ?? t('session.noProject'))
                  )}
                </Row>
                <Row label={t('common.bot')} muted={!info.botName}>
                  {info.botId && onOpenBot ? (
                    <button
                      type="button"
                      className={styles.link}
                      onClick={() => onOpenBot(info.botId!)}
                    >
                      {info.botName ?? info.botId}
                    </button>
                  ) : (
                    (info.botName ?? t('common.none'))
                  )}
                </Row>
                <Row label={t('common.model')} mono>
                  {info.model}
                </Row>
                <Row label={t('session.executionMode')}>
                  {modeLabel} · {purposeLabel}
                </Row>
                <Row
                  label={t('session.workingDirectory')}
                  mono
                  copy={info.cwd}
                  onCopy={onCopy}
                >
                  {info.cwd}
                </Row>
                <Row label="Worktree" muted={!info.worktree}>
                  {info.worktree ?? t('session.projectRoot')}
                </Row>
                <Row
                  label={t('session.parentSession')}
                  mono
                  muted={!info.parent}
                >
                  {info.parent ?? t('session.rootSession')}
                </Row>
                <Row
                  label={t('session.sessionId')}
                  mono
                  copy={info.id}
                  onCopy={onCopy}
                >
                  {info.id}
                </Row>
                <Row label={t('common.updatedAt')} muted>
                  {timestamp(info.updatedAt)}
                </Row>
              </div>
            </section>

            {info.plan.planning ||
            info.plan.approvedPlan ||
            info.plan.reason ? (
              <section className={styles.section}>
                <div className={styles.sectionHead}>
                  <h3 className={styles.sectionTitle}>{t('session.plan')}</h3>
                  <span className={styles.sectionMeta}>
                    {info.plan.planning
                      ? t('session.planning')
                      : t('session.leftPlanning')}
                  </span>
                </div>
                <div className={styles.card}>
                  {info.plan.reason ? (
                    <Row label={t('session.reason')}>{info.plan.reason}</Row>
                  ) : null}
                  {info.plan.approvedPlan ? (
                    <pre className={styles.planText}>
                      {info.plan.approvedPlan}
                    </pre>
                  ) : (
                    <p className={styles.planEmpty}>
                      {t('session.noApprovedPlan')}
                    </p>
                  )}
                </div>
              </section>
            ) : null}
          </>
        ) : null}

        {tab === 'turns' ? (
          <>
            <div className={styles.sectionHead}>
              <div>
                <h3 className={styles.sectionTitle}>
                  {t('session.callTrace')}
                </h3>
                <p className={styles.sectionDescription}>
                  {t('session.traceDescription')}
                </p>
              </div>
              <span className={styles.sectionMeta}>
                {tn('common.turns', turns.length)} · {formatTokens(total)} tok
              </span>
            </div>

            <SystemPromptSection
              prompt={systemPrompt}
              loading={systemPromptLoading}
              onRequest={onSystemPromptRequest}
            />

            {turnsLoading ? (
              <div className={styles.turnSkeleton} aria-busy="true">
                {['first', 'second', 'third', 'fourth'].map((key) => (
                  <div key={key} className={styles.skeletonRow}>
                    <span className={styles.skeletonDot} />
                    <span className={styles.skeletonLine} />
                    <span className={styles.skeletonShort} />
                  </div>
                ))}
              </div>
            ) : turns.length === 0 ? (
              <EmptyState
                compact
                title={t('session.noTurns')}
                description={t('session.noTurnsHint')}
              />
            ) : (
              <ol className={styles.timeline}>
                {turns.map((turn, index) => (
                  <TurnRow
                    key={turn.id}
                    turn={turn}
                    index={index}
                    onCopy={onCopy}
                  />
                ))}
              </ol>
            )}
          </>
        ) : null}

        {tab === 'tools' ? (
          <>
            <div className={styles.sectionHead}>
              <div>
                <h3 className={styles.sectionTitle}>{t('common.tools')}</h3>
                <p className={styles.sectionDescription}>
                  {t('session.toolsDescription')}
                </p>
              </div>
              <span className={styles.sectionMeta}>
                {toolsLoading
                  ? t('common.loading')
                  : tn('session.toolsEffective', effectiveCount)}
              </span>
            </div>
            <ToolList
              tools={tools}
              loading={toolsLoading}
              onToggle={onToggleTool}
              emptyTitle={t('session.noToolsAvailableYet')}
              emptyDescription={t('session.noToolsRegisteredForSession')}
            />
            <p className={styles.footnote}>{t('session.toolsFootnote')}</p>
          </>
        ) : null}

        {tab === 'settings' ? (
          <>
            <section className={styles.section}>
              <div className={styles.sectionHead}>
                <h3 className={styles.sectionTitle}>{t('session.execution')}</h3>
                <span className={styles.sectionMeta}>
                  {info.mode === 'confirm'
                    ? t('session.everyChangeAsked')
                    : t('session.takesEffectNextTurn')}
                </span>
              </div>
              <div className={styles.card}>
                <div className={styles.settingRow}>
                  <div className={styles.settingText}>
                    <span className={styles.settingTitle}>
                      {t('session.executionMode')}
                    </span>
                    <span className={styles.settingHint}>
                      {t('session.modeHint')}
                    </span>
                  </div>
                  <SegmentedControl
                    label={t('session.executionMode')}
                    value={info.mode}
                    options={modeOptions}
                    onChange={onModeChange}
                    disabledValues={
                      settingsDisabled
                        ? modeOptions.map((item) => item.value)
                        : undefined
                    }
                  />
                </div>
                <div className={styles.settingRow}>
                  <div className={styles.settingText}>
                    <span className={styles.settingTitle}>
                      {t('session.planMode')}
                    </span>
                    <span className={styles.settingHint}>
                      {t('session.planModeHint')}
                    </span>
                  </div>
                  <Switch
                    checked={info.plan.planning}
                    onChange={onPlanningChange}
                    disabled={settingsDisabled}
                    label={t('session.planMode')}
                  />
                </div>
              </div>
            </section>

            <section className={styles.section}>
              <div className={styles.sectionHead}>
                <h3 className={styles.sectionTitle}>
                  {t('session.modelAndTools')}
                </h3>
              </div>
              <div className={styles.card}>
                <Row label={t('common.model')} mono>
                  {info.model}
                </Row>
                <Row label={t('session.purpose')}>{purposeLabel}</Row>
                <div className={styles.settingRow}>
                  <div className={styles.settingText}>
                    <span className={styles.settingTitle}>
                      {t('session.toolPermissions')}
                    </span>
                    <span className={styles.settingHint}>
                      {info.toolAllow === null
                        ? t('session.toolPolicyDefault', {
                            deny: info.toolDeny.length,
                          })
                        : t('session.toolPolicyAllowed', {
                            allow: allowed.length,
                            deny: info.toolDeny.length,
                          })}
                    </span>
                  </div>
                  <button
                    type="button"
                    className={styles.manage}
                    onClick={() => onTabChange('tools')}
                  >
                    {t('session.manage')}
                    <ChevronRightIcon size={12} />
                  </button>
                </div>
              </div>
            </section>

            <section className={styles.section}>
              <div className={styles.sectionHead}>
                <h3 className={styles.sectionTitle}>{t('session.identity')}</h3>
              </div>
              <div className={styles.card}>
                <Row
                  label={t('session.sessionId')}
                  mono
                  copy={info.id}
                  onCopy={onCopy}
                >
                  {info.id}
                </Row>
                <Row
                  label={t('session.workingDirectory')}
                  mono
                  copy={info.cwd}
                  onCopy={onCopy}
                >
                  {info.cwd}
                </Row>
                <Row
                  label={t('session.parentSession')}
                  mono
                  muted={!info.parent}
                >
                  {info.parent ?? t('session.rootSession')}
                </Row>
              </div>
            </section>

            <p className={styles.footnote}>{t('session.settingsFootnote')}</p>
          </>
        ) : null}
      </div>
    </DetailPage>
  )
}
