// 代码块：语言标签 + 展开 + 复制 + 语法高亮。正文保持 Codex 的等宽密度，
// 超长行横向滚动而不是换行，避免行号/缩进语义被破坏。
// 流式期间不做高亮：半截代码块反复解析会明显掉帧。

import hljs from 'highlight.js/lib/common'
import { useMemo, useState } from 'react'
import {
  CheckIcon,
  CodeIcon,
  CollapseIcon,
  CopyIcon,
  ExpandIcon,
} from '../../icons'
import { t } from '../../i18n'
import { copyText } from '../../utils/clipboard'

export interface CodeBlockProps {
  code: string
  language?: string
  /** 覆盖左上角标签，例如「纯文本」。 */
  label?: string
  /** 仍在接收增量；开启时不解析高亮。 */
  streaming?: boolean
  /** 超过这个行数时默认折叠。 */
  maxLines?: number
  /** 是否允许展开/收起。 */
  collapsible?: boolean
  className?: string
}

const languageNames: Record<string, string> = {
  ts: 'TypeScript',
  tsx: 'TSX',
  js: 'JavaScript',
  jsx: 'JSX',
  mjs: 'JavaScript',
  json: 'JSON',
  sh: 'Shell',
  bash: 'Shell',
  shell: 'Shell',
  zsh: 'Shell',
  rust: 'Rust',
  rs: 'Rust',
  swift: 'Swift',
  kotlin: 'Kotlin',
  css: 'CSS',
  html: 'HTML',
  md: 'Markdown',
  markdown: 'Markdown',
  text: 'Plain text',
  plaintext: 'Plain text',
}

export function codeLanguageLabel(language?: string): string {
  if (!language) return t('session.streamPlainText')
  return languageNames[language.toLowerCase()] ?? language
}

export function CodeBlock({
  code,
  language,
  label,
  streaming = false,
  maxLines = 20,
  collapsible = false,
  className,
}: CodeBlockProps) {
  const lines = code.replace(/\n$/, '').split('\n')
  const overflows = collapsible && lines.length > maxLines
  const [expanded, setExpanded] = useState(!overflows)
  const [copied, setCopied] = useState(false)

  const shown = expanded ? code.replace(/\n$/, '') : lines.slice(0, maxLines).join('\n')

  // 高亮按「当前显示的行」计算：折叠时高亮整段会画出看不见的行。
  const highlighted = useMemo(() => {
    if (streaming) {
      return null
    }
    if (language && hljs.getLanguage(language)) {
      try {
        return hljs.highlight(shown, { language, ignoreIllegals: true }).value
      } catch {
        // 语言注册表里没有时退回纯文本。
      }
    }
    return null
  }, [shown, language, streaming])

  const onCopy = async () => {
    const ok = await copyText(code)
    if (!ok) return
    setCopied(true)
    window.setTimeout(() => setCopied(false), 1600)
  }

  return (
    <div
      className={['cx-stream', 'cx-code', className].filter(Boolean).join(' ')}
      data-collapsed={!expanded}
    >
      <div className="cx-code__bar">
        <span className="cx-code__lang">
          <CodeIcon size={14} strokeWidth={1.8} />
          {label ?? codeLanguageLabel(language)}
        </span>
        <span className="cx-code__actions">
          {overflows && (
            <button
              className="cx-code__btn"
              type="button"
              onClick={() => setExpanded((value) => !value)}
              aria-label={
                expanded
                  ? t('session.streamCodeCollapse')
                  : t('session.streamCodeExpand', { count: lines.length })
              }
              title={
                expanded
                  ? t('session.streamCodeCollapse')
                  : t('session.streamCodeExpand', { count: lines.length })
              }
            >
              {expanded ? <CollapseIcon size={14} /> : <ExpandIcon size={14} />}
            </button>
          )}
          <button
            className="cx-code__btn"
            type="button"
            onClick={onCopy}
            aria-label={copied ? t('session.streamCopied') : t('session.streamCopy')}
            title={copied ? t('session.streamCopied') : t('session.streamCopy')}
          >
            {copied ? (
              <CheckIcon size={14} className="cx-code__check" />
            ) : (
              <CopyIcon size={14} />
            )}
          </button>
        </span>
      </div>
      <pre className="cx-code__pre cx-scroll">
        {highlighted ? (
          <code
            className="hljs"
            // highlight.js 输出的是转义后的 HTML token，不包含用户脚本。
            // biome-ignore lint/security/noDangerouslySetInnerHtml: 同上，输入已转义
            dangerouslySetInnerHTML={{ __html: highlighted }}
          />
        ) : (
          <code className="hljs">{shown}</code>
        )}
      </pre>
      {overflows && !expanded && (
        <button
          className="cx-code__more"
          type="button"
          onClick={() => setExpanded(true)}
        >
          {t('session.streamCodeMore', { count: lines.length - maxLines })}
        </button>
      )}
    </div>
  )
}
import './code-block.css'
