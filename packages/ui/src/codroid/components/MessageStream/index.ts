// 消息流组件（Codex 形态）的公开入口。
//
// 只导出「消息流」：Transcript 与它的节点组件、派生函数、数据契约。
// 不包含窗口、侧栏、播放器、输入区——那些属于上层页面。

export { deriveStream, toolGroupSummary, toolLabel } from './derive'
export type { StreamBlock, StreamDiffFile, StreamDiffLine, StreamItem, StreamTool } from './stream-types'

export { Transcript, type TranscriptProps } from './Transcript'
export { TurnMeta, formatElapsed } from './TurnMeta'
export { UserMessage } from './UserMessage'
export { ReasoningBlock } from './ReasoningBlock'
export { ToolActivityGroup } from './ToolActivityGroup'
export { CommandOutput } from './CommandOutput'
export { EditedFilesCard } from './EditedFilesCard'
export { DiffPreview } from './DiffPreview'
export { Markdown, type MarkdownProps } from './Markdown'
export { CodeBlock, codeLanguageLabel, type CodeBlockProps } from './CodeBlock'
export { FileLink, parseCodexHref, type ParsedFileHref } from './FileLink'
export { PlainOutputCard } from './PlainOutputCard'
export { ApprovalCard } from './ApprovalCard'
export { DateDivider, NoticeRow, TurnActions } from './StreamRows'
export { IosButton, IosSelect } from './ios-controls'
