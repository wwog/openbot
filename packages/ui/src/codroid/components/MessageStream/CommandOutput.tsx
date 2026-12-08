// 终端输出卡：Shell 标签 + 等宽输出 + 成功/失败页脚。
// 用于工具组里的命令，也用于独立的 command 块；两者密度一致。

import { CheckIcon, SpinnerIcon, TerminalIcon, XIcon } from '../../icons'
import { t } from '../../i18n'

interface CommandOutputProps {
  label?: string
  text: string
  status: 'running' | 'done' | 'failed' | 'success'
}

export function CommandOutput({ label, text, status }: CommandOutputProps) {
  const failed = status === 'failed'
  const running = status === 'running'

  return (
    <div className="cx-stream cx-output" data-status={status}>
      <div className="cx-output__head">
        <TerminalIcon size={13} strokeWidth={1.8} />
        <span>{label ?? t('session.streamShell')}</span>
      </div>
      <pre className="cx-output__pre cx-scroll">
        <code>{text || t('session.streamOutputEmpty')}</code>
      </pre>
      <div className="cx-output__foot">
        {running ? (
          <>
            <SpinnerIcon size={13} className="cx-spin" />
            <span>{t('session.streamRunningShort')}</span>
          </>
        ) : failed ? (
          <>
            <XIcon size={13} />
            <span>{t('session.streamFailed')}</span>
          </>
        ) : (
          <>
            <CheckIcon size={13} />
            <span>{t('session.streamSuccess')}</span>
          </>
        )}
      </div>
    </div>
  )
}
import './command-output.css'
