// 行内文件引用：Codex 用蓝色文件图标 + 文件名 + (line N)。
// 只解析 codex://file/<path>#L<line> 与 codex://command/<cmd>，其余链接走普通外链。
// 不负责打开文件——宿主通过 onOpenFile 决定。

import type { ReactNode } from 'react'
import { FileCodeIcon } from '../../icons'

export interface ParsedFileHref {
  path: string
  line?: number
  command?: string
}

export function parseCodexHref(href?: string): ParsedFileHref | null {
  if (!href) return null
  if (href.startsWith('codex://file/')) {
    const rest = href.slice('codex://file/'.length)
    const [rawPath, hash] = rest.split('#')
    const lineMatch = hash?.match(/^L(\d+)$/)
    return {
      path: decodeURIComponent(rawPath ?? ''),
      line: lineMatch ? Number(lineMatch[1]) : undefined,
    }
  }
  if (href.startsWith('codex://command/')) {
    return {
      path: '',
      command: decodeURIComponent(href.slice('codex://command/'.length)),
    }
  }
  return null
}

interface FileLinkProps {
  href: string
  line?: number
  children: ReactNode
  onOpenFile?: (path: string, line?: number) => void
}

export function FileLink({ href, line, children, onOpenFile }: FileLinkProps) {
  const parsed = parseCodexHref(href)
  const path = parsed?.path ?? href
  const lineNo = line ?? parsed?.line
  const name = typeof children === 'string' ? children : path.split('/').pop()

  return (
    <a
      className="cx-file-link"
      href={href}
      title={lineNo ? `${path}:${lineNo}` : path}
      onClick={(event) => {
        event.preventDefault()
        onOpenFile?.(path, lineNo)
      }}
    >
      <FileCodeIcon size={14} strokeWidth={1.9} />
      <span className="cx-file-link__name">{name}</span>
      {lineNo !== undefined && (
        <span className="cx-file-link__line">(line {lineNo})</span>
      )}
    </a>
  )
}
