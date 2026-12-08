// Markdown 渲染：把 Codex 的正文排版固化在这里。
// 只支持消息里真实会出现的节点；不追求 CommonMark 完整性。
// 代码块懒折叠、文件链接走 codex:// 协议、表格横向滚动、流式光标贴在行尾。

import type { ReactNode } from 'react'
import { Children, isValidElement } from 'react'
import ReactMarkdown from 'react-markdown'
import type { Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { ExternalIcon } from '../../icons'
import { CodeBlock } from './CodeBlock'
import { FileLink, parseCodexHref } from './FileLink'

export interface MarkdownProps {
  children: string
  streaming?: boolean
  /** 推理正文使用更浅的灰度。 */
  tone?: 'default' | 'reasoning'
  /** 气泡内使用：字号/行高/颜色跟随容器，块间距收紧。 */
  compact?: boolean
  onOpenFile?: (path: string, line?: number) => void
}

function blockCodeOf(children: ReactNode): { code: string; language?: string } | null {
  const first = Children.toArray(children)[0]
  if (!isValidElement<{ className?: string; children?: ReactNode }>(first)) return null
  const className = first.props.className ?? ''
  const language = /language-([\w-]+)/.exec(className)?.[1]
  const raw = first.props.children
  const code = Array.isArray(raw) ? raw.join('') : String(raw ?? '')
  return { code, language }
}

export function Markdown({
  children,
  streaming = false,
  tone = 'default',
  compact = false,
  onOpenFile,
}: MarkdownProps) {
  const components: Components = {
    p: ({ node: _node, ...props }) => <p className="cx-md__p" {...props} />,
    h1: ({ node: _node, ...props }) => <h1 className="cx-md__h1" {...props} />,
    h2: ({ node: _node, ...props }) => <h2 className="cx-md__h2" {...props} />,
    h3: ({ node: _node, ...props }) => <h3 className="cx-md__h3" {...props} />,
    h4: ({ node: _node, ...props }) => <h4 className="cx-md__h4" {...props} />,
    strong: ({ node: _node, ...props }) => <strong className="cx-md__strong" {...props} />,
    em: ({ node: _node, ...props }) => <em {...props} />,
    del: ({ node: _node, ...props }) => <del {...props} />,
    hr: () => <hr className="cx-md__hr" />,
    ul: ({ node: _node, ...props }) => <ul className="cx-md__ul" {...props} />,
    ol: ({ node: _node, ...props }) => <ol className="cx-md__ol" {...props} />,
    li: ({ node: _node, ...props }) => <li className="cx-md__li" {...props} />,
    blockquote: ({ node: _node, ...props }) => (
      <blockquote className="cx-md__quote" {...props} />
    ),
    table: ({ node: _node, ...props }) => (
      <div className="cx-md__table-wrap cx-scroll" role="region" aria-label="Table">
        <table className="cx-md__table" {...props} />
      </div>
    ),
    a: ({ node: _node, href, children: linkChildren, ...props }) => {
      if (href && parseCodexHref(href)) {
        return (
          <FileLink href={href} onOpenFile={onOpenFile}>
            {linkChildren}
          </FileLink>
        )
      }
      const external = Boolean(href && /^https?:/.test(href))
      return (
        <a
          className="cx-md__a"
          href={href}
          target={external ? '_blank' : undefined}
          rel={external ? 'noreferrer noopener' : undefined}
          {...props}
        >
          {linkChildren}
          {external && (
            <ExternalIcon size={12} strokeWidth={2} className="cx-md__external" />
          )}
        </a>
      )
    },
    code: ({ node: _node, className, children: codeChildren, ...props }) => (
      <code className={className ? className : 'cx-md__code'} {...props}>
        {codeChildren}
      </code>
    ),
    pre: ({ children: preChildren }) => {
      const block = blockCodeOf(preChildren)
      if (!block) return <pre>{preChildren}</pre>
      return (
        <CodeBlock
          code={block.code}
          language={block.language}
          streaming={streaming}
          collapsible
          maxLines={16}
        />
      )
    },
    img: ({ node: _node, alt, ...props }) => (
      <img className="cx-md__img" alt={alt ?? ''} loading="lazy" {...props} />
    ),
    input: ({ node: _node, ...props }) => (
      <input className="cx-md__checkbox" type="checkbox" disabled {...props} />
    ),
  }

  return (
    <div
      className="cx-stream cx-md"
      data-streaming={streaming || undefined}
      data-tone={tone}
      data-compact={compact || undefined}
    >
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
        {children}
      </ReactMarkdown>
    </div>
  )
}
import './markdown.css'
import './file-link.css'
