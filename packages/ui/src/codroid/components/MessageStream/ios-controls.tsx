// glissé 的薄封装：只固定尺寸档位与字体，不覆盖它的玻璃材质。
// 消息流里的常态控件（按钮、下拉）一律从这里出，组件不直接 import glissé。
// 源与使用规范见 docs/style.md。

import { Button, Select } from '../base'
import type { ComponentProps } from 'react'
import './ios-controls.css'

export type IosButtonProps = ComponentProps<typeof Button>
export type IosSelectProps = ComponentProps<typeof Select>

export function IosButton({ className, size = 'sm', ...props }: IosButtonProps) {
  return (
    <Button
      className={['cx-ios-btn', className].filter(Boolean).join(' ')}
      size={size}
      {...props}
    />
  )
}

export function IosSelect({ className, size = 'sm', ...props }: IosSelectProps) {
  return (
    <Select
      className={['cx-ios-select', className].filter(Boolean).join(' ')}
      size={size}
      {...props}
    />
  )
}
