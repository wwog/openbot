// 日期分割、内容通知、回合底部操作。
// 这三者都是「流里的轻量节点」，不抢正文视觉。

import { useState } from 'react'
import {
  CheckIcon,
  CopyIcon,
  RefreshIcon,
  ReplyIcon,
  TextSelectIcon,
} from '../../icons'
import { Menu } from '../base'
import { useI18n } from '../../i18n'
import { copyText } from '../../utils/clipboard'
import type { StreamTone } from './stream-types'

export function DateDivider({ label }: { label: string }) {
  return (
    <div className="cx-stream cx-date" role="separator" aria-label={label}>
      <span>{label}</span>
    </div>
  )
}

export function NoticeRow({
  tone,
  text,
  detail,
}: {
  tone: StreamTone
  text: string
  detail?: string
}) {
  return (
    <div className="cx-stream cx-notice" data-tone={tone} title={detail}>
      <ReplyIcon size={14} strokeWidth={1.8} />
      <span className="cx-notice__text">{text}</span>
      {detail && <span className="cx-notice__detail">{detail}</span>}
    </div>
  )
}

interface TurnActionsProps {
  markdown: string
  onRestart?: () => void
}

export function TurnActions({ markdown, onRestart }: TurnActionsProps) {
  const { t } = useI18n()
  const [copied, setCopied] = useState(false)

  const onCopy = async () => {
    const ok = await copyText(markdown)
    if (!ok) return
    setCopied(true)
    window.setTimeout(() => setCopied(false), 1500)
  }

  return (
    <div className="cx-stream cx-turnactions">
      <button
        className="cx-turnactions__btn"
        type="button"
        onClick={onCopy}
        aria-label={
          copied ? t('session.streamCopied') : t('session.streamCopyReply')
        }
        title={copied ? t('session.streamCopied') : t('session.streamCopyReply')}
      >
        {copied ? <CheckIcon size={14} /> : <CopyIcon size={14} />}
      </button>
      <Menu
        className="cx-turnactions__menu"
        aria-label={t('session.streamMoreActions')}
        align="start"
        icon={<TextSelectIcon size={16} />}
        items={[
          {
            label: t('session.streamCopyPlain'),
            icon: <TextSelectIcon size={15} />,
            onSelect: () => void copyText(stripMarkdown(markdown)),
          },
          ...(onRestart
            ? [
                {
                  label: t('session.streamReplay'),
                  icon: <RefreshIcon size={15} />,
                  onSelect: () => onRestart(),
                },
              ]
            : []),
        ]}
      />
    </div>
  )
}

function stripMarkdown(text: string): string {
  return text
    .replace(/```[\s\S]*?```/g, (block) => block.replace(/```\w*\n?/g, ''))
    .replace(/[*_`>#]/g, '')
    .trim()
}
import './stream-rows.css'
