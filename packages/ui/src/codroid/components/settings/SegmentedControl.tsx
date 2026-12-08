// iOS 分段控件：glissé SegmentedControl 的属性适配层。
//
// 旧调用方用 `options: Array<{value,label}>` 与 `onChange`，并可能传
// `disabledValues`；glissé 用 `items` 与 `onValueChange`，没有逐项禁用。
// 逐项禁用暂时忽略：base 的分段控件没有该状态，禁用整个控件才符合它的语义。

import { SegmentedControl as BaseSegmented } from '../base'

export interface SegmentedOption<T extends string> {
  value: T
  label: string
}

export interface SegmentedControlProps<T extends string> {
  label?: string
  value: T
  options: Array<SegmentedOption<T>>
  onChange: (value: T) => void
  /** 保留参数以兼容旧调用；base 不支持逐项禁用。 */
  disabledValues?: T[]
  className?: string
}

export function SegmentedControl<T extends string>({
  label,
  value,
  options,
  onChange,
  className,
}: SegmentedControlProps<T>) {
  return (
    <BaseSegmented
      className={className}
      size="sm"
      aria-label={label}
      value={value}
      items={options.map((option) => ({
        value: option.value,
        label: option.label,
      }))}
      onValueChange={(next) => onChange(next as T)}
    />
  )
}
