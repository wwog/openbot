// 统一模态：glissé Modal 的属性适配层。
//
// 旧调用方用 `open` / `title` / `description` / `onClose` / `footer` / `width`
// / `closeDisabled`；glissé 用受控 `open` + `onOpenChange`，标题、关闭键与
// footer 都是它的组成部分。玻璃卡、滚动渐变与入场形变全部来自 base。
//
// `width` 保留为外层最大宽度：glissé 的 Modal 是固定档位的卡片，表单类面板
// 需要更宽时靠包一层限宽容器实现。

import type { ReactNode } from 'react'
import { Modal as BaseModal } from '../base'
import styles from './Modal.module.css'

export interface ModalProps {
  open: boolean
  title: string
  description?: string
  /** 面板宽度；省略时使用 440px。 */
  width?: number
  onClose: () => void
  /** 关闭按钮与遮罩点击是否禁用（提交中）。 */
  closeDisabled?: boolean
  children: ReactNode
  /** 底部操作区；不传则不渲染 footer。 */
  footer?: ReactNode
}

export function Modal({
  open,
  title,
  description,
  width = 440,
  onClose,
  closeDisabled = false,
  children,
  footer,
}: ModalProps) {
  return (
    <BaseModal
      open={open}
      onOpenChange={(next) => {
        if (!next && !closeDisabled) onClose()
      }}
      title={title}
      closeButton={!closeDisabled}
      dismissible={!closeDisabled}
      footer={footer}
      // 宽度交给内容容器：base 的卡片按视口定档，过宽的表单需要自己收。
      style={{ ['--lg-modal-width' as string]: `${width}px` }}
    >
      <div className={styles.inner}>
        {description ? (
          <p className={styles.description}>{description}</p>
        ) : null}
        {children}
      </div>
    </BaseModal>
  )
}
