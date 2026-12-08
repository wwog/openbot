// 回合元信息行：流式时显示实时耗时与脉冲，结束后显示「用时 X」。
// 点击展开模型/用量详情；模型名等由宿主传入，组件不读全局状态。

import { useEffect, useState } from 'react'
import { ChevronRightIcon, SpinnerIcon } from '../../icons'
import { useI18n } from '../../i18n'

interface TurnMetaProps {
  status: 'streaming' | 'complete' | 'interrupted'
  startedAt?: number
  /** 完成后的固定耗时；缺省时用 startedAt 与当前时间计算。 */
  durationMs?: number
  /** 展开详情里的模型名；缺省时整行只显示耗时。 */
  model?: string
}

/** Codex 式整秒时长：`7s` / `1m 12s`，不显示毫秒小数。 */
export function formatElapsed(ms: number): string {
  const total = Math.max(1, Math.round(ms / 1000))
  if (total < 60) {
    return `${total}s`
  }
  const minutes = Math.floor(total / 60)
  const seconds = total % 60
  if (minutes < 60) {
    return seconds > 0 ? `${minutes}m ${seconds}s` : `${minutes}m`
  }
  const hours = Math.floor(minutes / 60)
  const rest = minutes % 60
  return rest > 0 ? `${hours}h ${rest}m` : `${hours}h`
}

/** 流式期间每秒刷新一次 elapsed；完成后停止计时。 */
function useLiveElapsed(startedAt: number | undefined, active: boolean) {
  const [, tick] = useState(0)
  useEffect(() => {
    if (!active || !startedAt) {
      return
    }
    const timer = window.setInterval(() => tick((value) => value + 1), 1000)
    return () => window.clearInterval(timer)
  }, [active, startedAt])
  return startedAt ? Date.now() - startedAt : undefined
}

export function TurnMeta({ status, startedAt, durationMs, model }: TurnMetaProps) {
  const { t } = useI18n()
  const [open, setOpen] = useState(false)
  const streaming = status === 'streaming'
  const live = useLiveElapsed(startedAt, streaming)
  const elapsed = streaming ? live : durationMs

  return (
    <div className="cx-stream cx-turnmeta">
      <button
        className="cx-turnmeta__button"
        type="button"
        onClick={() => setOpen((value) => !value)}
        aria-expanded={open}
      >
        {streaming ? (
          <SpinnerIcon size={13} className="cx-turnmeta__spinner" />
        ) : null}
        <span>
          {streaming
            ? t('session.streamRunning')
            : t('session.streamUsedFor', {
                duration:
                  elapsed !== undefined ? formatElapsed(elapsed) : '—',
              })}
        </span>
        <ChevronRightIcon
          size={13}
          className="cx-turnmeta__chevron"
          data-open={open}
        />
      </button>
      {open && (
        <div className="cx-turnmeta__details">
          {model ? <span>{model}</span> : null}
          {model && startedAt ? <span aria-hidden="true">·</span> : null}
          {startedAt ? (
            <span>{new Date(startedAt).toLocaleTimeString()}</span>
          ) : null}
        </div>
      )}
    </div>
  )
}
import './turn-meta.css'
