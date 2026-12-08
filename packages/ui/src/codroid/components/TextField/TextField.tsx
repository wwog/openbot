// 统一输入框：单行走 glissé Input，多行走 lg-glass 包裹的原生 textarea。
//
// 两种形态共用同一份标签 / 提示排布，材质都来自 components/base：单行是
// glissé 的输入玻璃（含聚焦环、清除键），多行是同一张玻璃上放文本域。

import type { KeyboardEvent as ReactKeyboardEvent, ReactNode } from 'react'
import { useEffect, useRef } from 'react'
import { Glass, Input } from '../base'
import styles from './TextField.module.css'

export interface TextFieldProps {
  value: string
  onChange: (value: string) => void
  placeholder?: string
  label?: string
  hint?: string
  /** 多行输入：按内容自动长高，最多 240px。 */
  multiline?: boolean
  /** 多行时的初始行数，默认 4。 */
  rows?: number
  autoFocus?: boolean
  /** 自动聚焦延迟；推入路由的页面必须晚于 360ms 的入栈动画。 */
  autoFocusDelay?: number
  disabled?: boolean
  maxLength?: number
  /** 左侧装饰图标；仅单行使用。 */
  icon?: ReactNode
  className?: string
  onKeyDown?: (
    event: ReactKeyboardEvent<HTMLInputElement | HTMLTextAreaElement>,
  ) => void
}

/**
 * 表单输入框。
 *
 * 单行交给 glissé `Input`（玻璃、聚焦环、清除都自带）；多行没有对应的
 * glissé 控件，用 `Glass` 包一个原生 textarea，材质与单行保持一致。
 */
export function TextField({
  value,
  onChange,
  placeholder,
  label,
  hint,
  multiline = false,
  rows = 4,
  autoFocus = false,
  autoFocusDelay = 0,
  disabled = false,
  maxLength,
  icon,
  className,
  onKeyDown,
}: TextFieldProps) {
  const textareaRef = useRef<HTMLTextAreaElement>(null)
  const inputRef = useRef<HTMLInputElement>(null)

  // 多行输入随内容长高：先归零再读 scrollHeight，否则缩短时高度不会回退。
  useEffect(() => {
    if (!multiline) return
    const element = textareaRef.current
    if (!element) return
    element.style.height = 'auto'
    element.style.height = `${Math.min(element.scrollHeight, 240)}px`
  }, [value, multiline])

  // 不用原生 autoFocus：它会在页面推入动画开始前抢焦点，造成整页滚动。
  useEffect(() => {
    if (!autoFocus) return
    const element = multiline ? textareaRef.current : inputRef.current
    if (!element) return
    if (autoFocusDelay <= 0) {
      element.focus()
      return
    }
    const timer = window.setTimeout(() => element.focus(), autoFocusDelay)
    return () => window.clearTimeout(timer)
  }, [autoFocus, autoFocusDelay, multiline])

  return (
    <label
      className={[styles.field, className].filter(Boolean).join(' ')}
      data-disabled={disabled ? 'true' : undefined}
    >
      {label ? <span className={styles.label}>{label}</span> : null}
      {multiline ? (
        <Glass className={styles.multiline}>
          <textarea
            ref={textareaRef}
            className={styles.textarea}
            value={value}
            onChange={(event) => onChange(event.target.value)}
            onKeyDown={onKeyDown}
            placeholder={placeholder}
            rows={rows}
            disabled={disabled}
            maxLength={maxLength}
            aria-label={label ?? placeholder}
          />
        </Glass>
      ) : (
        <Input
          ref={inputRef}
          className={styles.input}
          size="md"
          value={value}
          onValueChange={onChange}
          onKeyDown={onKeyDown}
          placeholder={placeholder}
          disabled={disabled}
          maxLength={maxLength}
          icon={icon}
          clearable
          aria-label={label ?? placeholder}
        />
      )}
      {hint ? <span className={styles.hint}>{hint}</span> : null}
    </label>
  )
}
