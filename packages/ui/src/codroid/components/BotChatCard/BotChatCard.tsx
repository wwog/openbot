import { useI18n } from '../../i18n'
import type { BotCardView, BotPlanStepView } from '../../model'
import styles from './BotChatCard.module.css'

export interface BotChatCardProps {
  cards: BotCardView[]
  /** 点执行会话卡片时推入会话页。 */
  onOpenSession?: (sessionId: string) => void
  /** 点 bot 间消息卡片时跳转到另一个 bot。 */
  onOpenBot?: (botId: string) => void
}

type Translate = ReturnType<typeof useI18n>['t']

function kindLabel(kind: string, t: Translate): string {
  switch (kind) {
    case 'request':
      return t('bot.messageKindRequest')
    case 'response':
      return t('bot.messageKindResponse')
    case 'notify':
      return t('bot.messageKindNotify')
    case 'handoff':
      return t('bot.messageKindHandoff')
    default:
      return kind
  }
}

function statusLabel(status: string, t: Translate): string {
  switch (status) {
    case 'running':
      return t('bot.statusRunning')
    case 'waiting':
      return t('bot.statusWaiting')
    case 'done':
      return t('bot.statusDone')
    case 'failed':
      return t('bot.statusFailed')
    case 'cancelled':
      return t('bot.statusCancelled')
    case 'blocked':
      return t('bot.statusBlocked')
    case 'pending':
      return t('bot.statusPending')
    case 'allowed':
      return t('bot.statusAllowed')
    case 'denied':
      return t('bot.statusDenied')
    case 'expired':
      return t('bot.statusExpired')
    default:
      return status
  }
}

function tone(status: string): string {
  if (status === 'done' || status === 'allowed') return styles.done
  if (status === 'failed' || status === 'denied' || status === 'expired') {
    return styles.failed
  }
  if (status === 'running') return styles.running
  return styles.waiting
}

function stepMark(status: string): string {
  if (status === 'done') return '✓'
  if (status === 'running') return '●'
  if (status === 'failed' || status === 'blocked') return '!'
  return '○'
}

function PlanStepRow({
  step,
  onOpenSession,
}: {
  step: BotPlanStepView
  onOpenSession?: (sessionId: string) => void
}) {
  const { t } = useI18n()
  const clickable = Boolean(step.sessionId && onOpenSession)
  const content = (
    <>
      <span className={styles.stepMark} data-status={step.status}>
        {stepMark(step.status)}
      </span>
      <span className={styles.stepBody}>
        <span className={styles.stepTitle}>{step.title}</span>
        {step.summary ? (
          <span className={styles.stepSummary}>{step.summary}</span>
        ) : null}
      </span>
      <span
        className={[styles.statusPill, tone(step.status)]
          .filter(Boolean)
          .join(' ')}
      >
        {statusLabel(step.status, t)}
      </span>
    </>
  )
  if (!clickable) {
    return <div className={styles.step}>{content}</div>
  }
  return (
    <button
      type="button"
      className={[styles.step, styles.clickable].join(' ')}
      onClick={() => onOpenSession?.(step.sessionId as string)}
    >
      {content}
    </button>
  )
}

function cardIdentity(card: BotCardView): string {
  switch (card.kind) {
    case 'todo':
      return `todo:${card.list}`
    case 'plan':
      return `plan:${card.planId}`
    case 'dispatch':
      return `dispatch:${card.sessionId}`
    case 'approval':
      return `approval:${card.approvalId}`
    case 'bot_message':
      return `bot:${card.fromId}:${card.toId}:${card.text}`
    case 'notice':
      return `notice:${card.text}`
  }
}

/** 机器人聊天里的可变执行卡片：todo、plan、dispatch、approval、notice。 */
export function BotChatCard({
  cards,
  onOpenSession,
  onOpenBot,
}: BotChatCardProps) {
  const { t } = useI18n()
  if (cards.length === 0) {
    return null
  }
  return (
    <div className={styles.stack}>
      {cards.map((card) => {
        switch (card.kind) {
          case 'todo': {
            const done = card.items.filter(
              (item) => item.status === 'completed',
            ).length
            return (
              <section key={cardIdentity(card)} className={styles.card}>
                <header className={styles.header}>
                  <span className={styles.title}>{t('bot.taskList')}</span>
                  <span className={styles.meta}>
                    {done}/{card.items.length}
                  </span>
                </header>
                <ul className={styles.todoList}>
                  {card.items.map((item) => (
                    <li
                      key={`${item.content}:${item.status}`}
                      className={styles.todoItem}
                      data-status={item.status}
                    >
                      <span
                        className={styles.todoMark}
                        data-status={item.status}
                      >
                        {item.status === 'completed'
                          ? '✓'
                          : item.status === 'in_progress'
                            ? '●'
                            : '○'}
                      </span>
                      <span className={styles.todoText}>{item.content}</span>
                    </li>
                  ))}
                </ul>
                {card.explanation ? (
                  <p className={styles.explanation}>{card.explanation}</p>
                ) : null}
              </section>
            )
          }
          case 'plan':
            return (
              <section key={`plan:${card.planId}`} className={styles.card}>
                <header className={styles.header}>
                  <span className={styles.title}>{t('bot.executionPlan')}</span>
                  <span
                    className={[styles.statusPill, tone(card.status)]
                      .filter(Boolean)
                      .join(' ')}
                  >
                    {statusLabel(card.status, t)}
                  </span>
                </header>
                <div className={styles.stepList}>
                  {card.steps.map((step) => (
                    <PlanStepRow
                      key={step.key}
                      step={step}
                      onOpenSession={onOpenSession}
                    />
                  ))}
                </div>
                {card.wait ? (
                  <p className={styles.explanation}>
                    {card.wait.mode === 'any'
                      ? t('bot.waitingForAnyDependency')
                      : t('bot.waitingForAllDependencies')}
                  </p>
                ) : null}
              </section>
            )
          case 'dispatch':
            return (
              <section
                key={`dispatch:${card.sessionId}`}
                className={styles.card}
              >
                <header className={styles.header}>
                  <span className={styles.title}>
                    {card.title?.trim() || t('bot.executionSession')}
                  </span>
                  <span
                    className={[styles.statusPill, tone(card.status)]
                      .filter(Boolean)
                      .join(' ')}
                  >
                    {statusLabel(card.status, t)}
                  </span>
                </header>
                {card.summary ? (
                  <p className={styles.summary}>{card.summary}</p>
                ) : null}
                <footer className={styles.footer}>
                  <button
                    type="button"
                    className={styles.action}
                    onClick={() => onOpenSession?.(card.sessionId)}
                    disabled={!onOpenSession}
                  >
                    {t('bot.viewExecution')}
                  </button>
                </footer>
              </section>
            )
          case 'approval':
            return (
              <section
                key={`approval:${card.approvalId}`}
                className={styles.card}
              >
                <header className={styles.header}>
                  <span className={styles.title}>{t('bot.awaitingApproval')}</span>
                  <span
                    className={[styles.statusPill, tone(card.status)]
                      .filter(Boolean)
                      .join(' ')}
                  >
                    {statusLabel(card.status, t)}
                  </span>
                </header>
                <p className={styles.summary}>{card.title}</p>
                <footer className={styles.footer}>
                  <button
                    type="button"
                    className={styles.action}
                    onClick={() => onOpenSession?.(card.sessionId)}
                    disabled={!onOpenSession}
                  >
                    {t('bot.openSession')}
                  </button>
                </footer>
              </section>
            )
          case 'bot_message': {
            const otherId = card.outgoing ? card.toId : card.fromId
            const otherName =
              (card.outgoing ? card.toName : card.fromName) ??
              t('bot.otherBotName')
            return (
              <section
                key={cardIdentity(card)}
                className={styles.card}
                data-bot-message={card.outgoing ? 'out' : 'in'}
              >
                <header className={styles.header}>
                  <span className={styles.title}>
                    {card.outgoing
                      ? t('bot.sentTo', { name: otherName })
                      : t('bot.receivedFrom', { name: otherName })}
                  </span>
                  <span className={styles.meta}>
                    {kindLabel(card.messageKind, t)}
                  </span>
                </header>
                <p className={styles.summary}>{card.text}</p>
                <footer className={styles.footer}>
                  <button
                    type="button"
                    className={styles.action}
                    onClick={() => onOpenBot?.(otherId)}
                    disabled={!onOpenBot}
                  >
                    {t('bot.openBot', { name: otherName })}
                  </button>
                </footer>
              </section>
            )
          }
          case 'notice':
            return (
              <p
                key={cardIdentity(card)}
                className={styles.notice}
                data-level={card.level}
              >
                {card.text}
              </p>
            )
          default:
            return null
        }
      })}
    </div>
  )
}
