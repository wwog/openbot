// iOS 开关：glissé Switch 的属性适配层。
//
// 旧调用方用 `checked` / `onChange` / `label`；glissé 用 `checked` /
// `onCheckedChange`。透镜与弹簧来自 base，这里只做命名与无障碍标签映射。

import { Switch as BaseSwitch } from '../base'

export interface SwitchProps {
  checked: boolean
  onChange: (checked: boolean) => void
  /** 无障碍标签；没有可见文字时必填。 */
  label: string
  disabled?: boolean
}

export function Switch({
  checked,
  onChange,
  label,
  disabled = false,
}: SwitchProps) {
  return (
    <BaseSwitch
      checked={checked}
      onCheckedChange={onChange}
      aria-label={label}
      title={label}
      disabled={disabled}
    />
  )
}
