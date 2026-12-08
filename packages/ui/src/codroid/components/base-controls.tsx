// 侧栏/路由层的基础件桥：把 glissé 的常态控件收敛成 Codroid 的调用形状。
//
// 这里是「旧组件名 → base 实现」的唯一映射点：页面继续按 Codroid 的语义调用，
// 真正的玻璃材质、按压反馈与透镜全部来自 components/base。新增基础件时优先
// 在这里加一层，而不是在新页面里直接 import base 再各写一套尺寸。

import { SearchIcon, XIcon } from '../icons'
import { useEffect, useRef, useState } from 'react'
import type { ReactNode } from 'react'
import { Button, SearchField as BaseSearchField } from './base'
import { useI18n } from '../i18n'
import styles from './base-controls.module.css'

/* ------------------------------------------------------------------ */
/* 搜索框：收起是圆形图标键，点击后向右展开                            */
/* ------------------------------------------------------------------ */

export interface SearchFieldProps {
  value: string
  onChange: (value: string) => void
  placeholder?: string
  /** 展开态回调；侧栏用它决定标题是否让位。 */
  onExpandedChange?: (expanded: boolean) => void
  /**
   * 展开时是否自动聚焦。
   *
   * 页面正在做入栈动画时必须关闭：聚焦会让浏览器滚动容器，页面会闪一下并越界。
   */
  autoFocus?: boolean
  className?: string
}

/**
 * 可收缩搜索框：收起时是一枚与「+」同款的圆形玻璃键，点击后向右展开成输入框。
 *
 * 收起态用 glissé `Button`（icon-only 自动变成正圆），展开态用 glissé
 * `SearchField`；宽度过渡由 CSS 完成，两态共用同一枚玻璃底。
 */
export function SearchField({
  value,
  onChange,
  placeholder,
  onExpandedChange,
  autoFocus = true,
  className,
}: SearchFieldProps) {
  const { t } = useI18n()
  const [open, setOpen] = useState(Boolean(value))
  const inputRef = useRef<HTMLInputElement>(null)
  const rootRef = useRef<HTMLDivElement>(null)

  // 有内容时保持展开，搜索中途不会被收起。
  const expanded = open || value.length > 0

  useEffect(() => {
    onExpandedChange?.(expanded)
  }, [expanded, onExpandedChange])

  useEffect(() => {
    if (!expanded || !autoFocus) return
    // 展开动画开始后再聚焦，避免焦点环在宽度为 0 时闪一下。
    const timer = window.setTimeout(() => inputRef.current?.focus(), 90)
    return () => window.clearTimeout(timer)
  }, [expanded, autoFocus])

  const collapse = () => {
    if (value) return
    setOpen(false)
  }

  return (
    <div
      ref={rootRef}
      className={[styles.searchShell, className].filter(Boolean).join(' ')}
      data-open={expanded ? 'true' : undefined}
      role="search"
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node)) {
          collapse()
        }
      }}
    >
      {expanded ? (
        <BaseSearchField
          ref={inputRef}
          className={styles.search}
          size="sm"
          value={value}
          onValueChange={onChange}
          placeholder={placeholder}
          aria-label={placeholder}
          trailing={
            <Button
              size="sm"
              icon={<XIcon size={12} />}
              aria-label={t('settings.clearSearch')}
              onClick={() => {
                if (value) {
                  onChange('')
                  inputRef.current?.focus()
                } else {
                  setOpen(false)
                }
              }}
              className={styles.searchAction}
            />
          }
          onKeyDown={(event) => {
            if (event.key === 'Escape') {
              event.preventDefault()
              if (value) onChange('')
              else {
                setOpen(false)
                inputRef.current?.blur()
              }
            }
          }}
        />
      ) : (
        <Button
          size="sm"
          icon={<SearchIcon size={15} />}
          aria-label={placeholder ?? t('settings.search')}
          title={placeholder ?? t('settings.search')}
          onClick={() => setOpen(true)}
        />
      )}
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* 圆形图标按钮                                                        */
/* ------------------------------------------------------------------ */

export interface GlassIconButtonProps {
  icon: ReactNode
  label: string
  onClick?: () => void
  disabled?: boolean
  className?: string
}

/**
 * 顶栏圆形图标键：glissé Button 的 icon-only 形态（自动正圆）。
 *
 * 固定 28×28：base Button 的内容形变动画会写内联 width，图标键不需要这段
 * 动画，宽度被写死可避免它把父级 flex 行撑开。
 */
export function GlassIconButton({
  icon,
  label,
  onClick,
  disabled = false,
  className,
}: GlassIconButtonProps) {
  return (
    <Button
      size="sm"
      icon={icon}
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={onClick}
      className={['lg-icon-button', className].filter(Boolean).join(' ')}
    />
  )
}
