// 审批卡：等待用户决定的工具调用。琥珀色描边只在待决状态出现；
// 选项由宿主给出（once / session / project / deny），三档动作按危险梯度排列。
// 决定后本地立即反馈；真正执行由宿主通过 onApprove / onDeny 接管。

import { useEffect, useState } from 'react'
import {
  CheckIcon,
  ShieldQuestionIcon,
  TerminalIcon,
  XIcon,
} from '../../icons'
import { useI18n } from '../../i18n'
import type { ApprovalOptionView, ApprovalView } from '../../model'
import { IosButton } from './ios-controls'

export interface ApprovalCardProps {
  approval: ApprovalView
  busy?: boolean
  onApprove?: (approval: ApprovalView, option?: ApprovalOptionView) => void
  onDeny?: (approval: ApprovalView) => void
  className?: string
}

const OPTION_LABEL = {
  once: 'session.streamApprovalOnce',
  session: 'session.optionAllowSession',
  project: 'session.optionAllowProject',
  deny: 'session.streamApprovalDeny',
} as const

/** 命令字段可能是 JSON 字符串；抽出一行可读的命令。 */
function commandText(command?: string): string {
  if (!command) {
    return ''
  }
  try {
    const value = JSON.parse(command) as unknown
    if (value && typeof value === 'object') {
      const record = value as Record<string, unknown>
      for (const key of ['command', 'cmd', 'path', 'url', 'query']) {
        if (typeof record[key] === 'string') {
          return record[key]
        }
      }
      if (Array.isArray(record.paths)) {
        return (record.paths as unknown[]).join(' · ')
      }
    }
  } catch {
    // 不是 JSON 就按原始文本展示。
  }
  return command
}

function isCommandTool(toolName?: string): boolean {
  return Boolean(
    toolName && /bash|shell|exec|command|run/i.test(toolName),
  )
}

export function ApprovalCard({
  approval,
  busy = false,
  onApprove,
  onDeny,
  className,
}: ApprovalCardProps) {
  const { t } = useI18n()
  const [decided, setDecided] = useState<ApprovalOptionView | null>(null)
  const disabled = busy || decided !== null

  useEffect(() => {
    setDecided(null)
  }, [approval.id])

  const decide = (option: ApprovalOptionView) => {
    if (disabled) {
      return
    }
    setDecided(option)
    if (option === 'deny') {
      onDeny?.(approval)
      return
    }
    onApprove?.(approval, option)
  }

  const command = commandText(approval.command)
  const options = approval.options ?? ['once', 'deny']
  const extras = options.filter(
    (option) => option === 'session' || option === 'project',
  )

  return (
    <div
      className={['cx-stream', 'cx-approval', className].filter(Boolean).join(' ')}
      data-resolved={decided !== null || undefined}
      aria-label={approval.title}
    >
      <div className="cx-approval__head">
        <span className="cx-approval__tile" aria-hidden="true">
          <ShieldQuestionIcon size={18} strokeWidth={1.8} />
        </span>
        <div className="cx-approval__meta">
          <div className="cx-approval__title">{approval.title}</div>
          {approval.description ? (
            <p className="cx-approval__detail">{approval.description}</p>
          ) : null}
          {approval.risk ? (
            <span className="cx-approval__risk" data-risk={approval.risk}>
              {t(
                approval.risk === 'high'
                  ? 'session.riskHigh'
                  : approval.risk === 'medium'
                    ? 'session.riskMedium'
                    : 'session.riskLow',
              )}
            </span>
          ) : null}
        </div>
      </div>

      {command ? (
        <div className="cx-approval__command">
          <TerminalIcon size={13} />
          <code>
            {isCommandTool(approval.toolName) ? '$ ' : ''}
            {command}
          </code>
        </div>
      ) : null}

      {decided === null ? (
        <div className="cx-approval__actions">
          <IosButton
            variant="filled"
            disabled={disabled}
            onClick={() => decide('once')}
          >
            {t('session.streamApprovalOnce')}
          </IosButton>
          {extras.map((option) => (
            <IosButton
              key={option}
              disabled={disabled}
              onClick={() => decide(option)}
            >
              {t(OPTION_LABEL[option])}
            </IosButton>
          ))}
          <IosButton destructive disabled={disabled} onClick={() => decide('deny')}>
            {t('session.streamApprovalDeny')}
          </IosButton>
        </div>
      ) : (
        <div
          className="cx-approval__result"
          data-decision={decided === 'deny' ? 'deny' : 'allow'}
          role="status"
          aria-live="polite"
        >
          {decided === 'deny' ? <XIcon size={14} /> : <CheckIcon size={14} />}
          <span>
            {decided === 'deny'
              ? t('session.streamApprovalDenied')
              : decided === 'once'
                ? t('session.streamApprovalAllowedOnce')
                : t('session.streamApprovalAllowedAlways')}
          </span>
        </div>
      )}
    </div>
  )
}
import './approval-card.css'
