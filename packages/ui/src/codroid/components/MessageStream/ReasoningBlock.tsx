// 思考块：流式时自动展开并逐字滚动，结束后折叠成「思考了 Xs」。
// 每段思考自己计时（从第一次增量到流式结束），不用整个 turn 的耗时。

import { useEffect, useRef, useState } from 'react'
import { ChevronDownIcon } from '../../icons'
import { useI18n } from '../../i18n'
import { Markdown } from './Markdown'
import { formatElapsed } from './TurnMeta'

interface ReasoningBlockProps {
  text: string
  streaming: boolean
  /** turn 总耗时；单段思考没有自己的计时数据时兜底。 */
  durationMs?: number
}

export function ReasoningBlock({ text, streaming, durationMs }: ReasoningBlockProps) {
  const { t } = useI18n()
  const [expanded, setExpanded] = useState(streaming)
  const touched = useRef(false)
  const bodyRef = useRef<HTMLDivElement>(null)
  const startedAtRef = useRef<number | null>(null)
  const [ownElapsed, setOwnElapsed] = useState<number | undefined>(undefined)

  useEffect(() => {
    if (streaming) {
      startedAtRef.current ??= Date.now()
      return
    }
    if (startedAtRef.current !== null && ownElapsed === undefined) {
      setOwnElapsed(Date.now() - startedAtRef.current)
    }
  }, [streaming, ownElapsed])

  useEffect(() => {
    if (!touched.current) {
      setExpanded(streaming)
    }
  }, [streaming])

  useEffect(() => {
    if (streaming && expanded) {
      const body = bodyRef.current
      if (body) {
        body.scrollTop = body.scrollHeight
      }
    }
  }, [text, streaming, expanded])

  const elapsed = ownElapsed ?? durationMs
  const label = streaming
    ? t('session.thinking')
    : elapsed && elapsed >= 1000
      ? t('session.thoughtFor', { duration: formatElapsed(elapsed) })
      : t('session.thought')

  return (
    <div className="cx-stream cx-reasoning" data-streaming={streaming || undefined}>
      <button
        type="button"
        className="cx-reasoning__head"
        aria-expanded={expanded}
        onClick={() => {
          touched.current = true
          setExpanded((value) => !value)
        }}
      >
        <span className={streaming ? 'cx-shimmer' : 'cx-reasoning__label'}>
          {label}
        </span>
        <ChevronDownIcon
          size={13}
          className="cx-reasoning__chevron"
          data-open={expanded}
        />
      </button>
      <div
        className="cx-collapse"
        data-open={expanded}
        aria-hidden={!expanded}
      >
        <div className="cx-collapse__inner">
          <div ref={bodyRef} className="cx-reasoning__body">
            <Markdown tone="reasoning" streaming={streaming}>
              {text}
            </Markdown>
          </div>
        </div>
      </div>
    </div>
  )
}
import './stream-parts.css'
