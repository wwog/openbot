// 行级 diff 预览：旧/新行号 + 文本，删/增背景色。
// 不折叠内容，超长行横向滚动；行号列固定宽度，保持对齐。

import { useState } from 'react'
import { CheckIcon, CopyIcon } from '../../icons'
import { t } from '../../i18n'
import { copyText } from '../../utils/clipboard'
import type { StreamDiffFile } from './stream-types'

export function DiffPreview({ file }: { file: StreamDiffFile }) {
  const [copied, setCopied] = useState(false)
  const lines = file.diff ?? []

  const onCopy = async () => {
    const ok = await copyText(lines.map((line) => line.text).join('\n'))
    if (!ok) return
    setCopied(true)
    window.setTimeout(() => setCopied(false), 1500)
  }

  return (
    <div className="cx-stream cx-diff">
      <div className="cx-diff__head">
        <span className="cx-diff__path">{file.path}</span>
        <span className="cx-diff__stats">
          <span className="cx-diff__add">+{file.additions}</span>
          <span className="cx-diff__del">-{file.deletions}</span>
        </span>
        <button
          className="cx-diff__copy"
          type="button"
          onClick={onCopy}
          aria-label={
            copied ? t('session.streamCopied') : t('session.streamCopyDiff')
          }
        >
          {copied ? <CheckIcon size={13} /> : <CopyIcon size={13} />}
        </button>
      </div>
      <div className="cx-diff__body cx-scroll">
        {lines.map((line, index) => (
          <div
            className="cx-diff__row"
            data-type={line.type}
            key={`${index}-${line.text.slice(0, 12)}`}
          >
            <span className="cx-diff__no">{line.oldNo ?? ''}</span>
            <span className="cx-diff__no">{line.newNo ?? ''}</span>
            <span className="cx-diff__sign" aria-hidden="true">
              {line.type === 'add' ? '+' : line.type === 'del' ? '-' : ' '}
            </span>
            <span className="cx-diff__text">{line.text || '\u00a0'}</span>
          </div>
        ))}
      </div>
    </div>
  )
}
import './diff-preview.css'
