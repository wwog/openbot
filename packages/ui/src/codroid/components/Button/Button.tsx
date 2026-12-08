// 统一按钮：glissé Button 的语义适配层。
//
// Codroid 页面按 `tone` 表达意图（primary / secondary / danger / plain），
// 这里映射成 glissé 的 variant / destructive：材质、按压缩放与折射全部来自
// base，不再维护第二套高度与配色。

import type { ButtonHTMLAttributes } from 'react'
import { Button as BaseButton } from '../base'

export type ButtonTone = 'primary' | 'secondary' | 'danger' | 'plain'

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  tone?: ButtonTone
}

export function Button({
  tone = 'secondary',
  className,
  type = 'button',
  ...rest
}: ButtonProps) {
  // primary 是面板里唯一的主操作，用实心填充；danger 用红色玻璃；
  // secondary / plain 都是普通玻璃，plain 只是不占据视觉重量。
  const variant = tone === 'primary' ? 'filled' : 'glass'
  return (
    <BaseButton
      type={type}
      variant={variant}
      destructive={tone === 'danger'}
      size="md"
      className={className}
      {...rest}
    />
  )
}
