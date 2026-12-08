// iOS 下拉：glissé Select 的属性适配层。
//
// 旧调用方用 `options` / `onChange` / `ariaLabel` / `block` / `compact`；
// glissé 用 `items` / `onValueChange` / `aria-label`。原生 select 由 glissé
// 自己包成玻璃按钮，菜单交给系统，不再维护第二套浮层定位逻辑。

import { Select as BaseSelect } from '../base'
import styles from './SelectMenu.module.css'

export interface SelectOption {
  value: string
  label: string
}

export interface SelectMenuProps {
  value: string
  options: SelectOption[]
  onChange: (value: string) => void
  placeholder?: string
  disabled?: boolean
  ariaLabel?: string
  /** 表单里占满整行时使用；映射到 base 的 width:100%。 */
  block?: boolean
  /** 输入框工具栏里的紧凑尺寸；映射到 base 的 sm 档。 */
  compact?: boolean
}

export function SelectMenu({
  value,
  options,
  onChange,
  placeholder,
  disabled = false,
  ariaLabel,
  block = false,
  compact = false,
}: SelectMenuProps) {
  const items =
    placeholder && !options.some((option) => option.value === value)
      ? [{ value, label: placeholder, disabled: true }, ...options]
      : options
  return (
    <BaseSelect
      size={compact ? 'sm' : 'md'}
      className={block ? styles.block : undefined}
      style={block ? { width: '100%' } : undefined}
      value={value}
      items={items}
      onValueChange={onChange}
      disabled={disabled}
      aria-label={ariaLabel}
    />
  )
}
