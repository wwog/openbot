// 纯文本输出卡：复用代码块的外壳，但标签固定为宿主给的 label。
// 与工具组里的 Shell 输出区分：这里表达的是模型直接给出的文本结果。

import { CodeBlock } from './CodeBlock'

export function PlainOutputCard({ label, text }: { label: string; text: string }) {
  return (
    <div className="cx-stream cx-plain">
      <CodeBlock code={text} label={label} maxLines={14} collapsible />
    </div>
  )
}
import './plain-output.css'
