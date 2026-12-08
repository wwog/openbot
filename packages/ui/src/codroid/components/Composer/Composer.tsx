// Codex 形态的输入区：Glass 材质外壳，输入在上，底部工具栏在下。
//
// 工具栏左侧是附件、审批范围与计划开关，右侧是实心圆形发送键；忙碌时发送键
// 换成停止键。可点击控件来自 components/base（glissé），不再手写仿玻璃样式。

import type { KeyboardEvent as ReactKeyboardEvent } from 'react'
import { useEffect, useRef } from 'react'
import { useI18n } from '../../i18n'
import { ArrowUpIcon, ListChecksIcon, PlusIcon, StopIcon } from '../../icons'
import type { SessionModeView } from '../../model'
import { Glass, Select } from '../base'
import styles from './Composer.module.css'

export interface ComposerProps {
  value: string
  onChange: (value: string) => void
  onSubmit: (value: string) => void
  onStop?: () => void
  /** 左侧加号按钮；未提供时按钮禁用。 */
  onAttach?: () => void
  attachLabel?: string
  busy?: boolean
  disabled?: boolean
  placeholder?: string
  hint?: string
  autoFocus?: boolean
  /**
   * 自动聚焦延迟（毫秒）。
   *
   * 页面正在入栈时必须晚于路由动画（≥360ms）；立即聚焦会让滚动容器去追输入框，
   * 整页会冲出可视边界。
   */
  autoFocusDelay?: number
  className?: string
  /** 当前会话的执行模式；未提供时隐藏模式选择。 */
  mode?: SessionModeView
  onModeChange?: (mode: SessionModeView) => void
  /** 计划模式是独立开关，与上面三个模式正交。 */
  planning?: boolean
  onPlanningChange?: (planning: boolean) => void
  /** 会话尚未就绪或正在切换时禁用模式控件。 */
  modeDisabled?: boolean
}

/**
 * Codex 形态的输入区：一枚 Glass 圆角面板，输入在上，底部工具栏在下。
 *
 * 玻璃由 `Glass` 提供（折射、边框、按压反馈都来自 glissé），这里只负责
 * 文本域高度与工具栏排布，避免再写一套仿玻璃的 border/box-shadow。
 */
export function Composer({
  value,
  onChange,
  onSubmit,
  onStop,
  onAttach,
  attachLabel,
  busy = false,
  disabled = false,
  placeholder,
  hint,
  autoFocus = false,
  autoFocusDelay = 0,
  className,
  mode = 'confirm',
  onModeChange,
  planning = false,
  onPlanningChange,
  modeDisabled = false,
}: ComposerProps) {
  const { t } = useI18n()
  // Codex 的三种审批范围，对应会话的三种执行模式。
  const modeItems = [
    { value: 'confirm', label: t('session.modeConfirm') },
    { value: 'autonomous', label: t('session.modeAutonomous') },
    { value: 'full_access', label: t('session.modeFullAccess') },
  ]
  const attachText = attachLabel ?? t('session.addAttachment')
  const placeholderText = placeholder ?? t('session.composerPlaceholder')
  const textareaRef = useRef<HTMLTextAreaElement>(null)

  useEffect(() => {
    const element = textareaRef.current
    if (!element) return
    element.style.height = 'auto'
    element.style.height = `${Math.min(element.scrollHeight, 160)}px`
  }, [value])

  // 不用原生 autoFocus：路由推入动画期间抢焦点会让整页跟着滚动。
  // 延迟到动画结束后再聚焦；0 表示调用方确认当前没有推入动画（例如弹窗）。
  useEffect(() => {
    if (!autoFocus) return
    const element = textareaRef.current
    if (!element) return
    if (autoFocusDelay <= 0) {
      element.focus()
      return
    }
    const timer = window.setTimeout(() => element.focus(), autoFocusDelay)
    return () => window.clearTimeout(timer)
  }, [autoFocus, autoFocusDelay])

  const canSubmit = value.trim().length > 0 && !disabled && !busy

  const submit = () => {
    if (!canSubmit) return
    onSubmit(value.trim())
  }

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key !== 'Enter' || event.shiftKey) return
    if (event.nativeEvent.isComposing) return
    event.preventDefault()
    submit()
  }

  return (
    <div
      className={[styles.wrap, className ?? ''].filter(Boolean).join(' ')}
      data-disabled={disabled ? 'true' : undefined}
    >
      <Glass className={styles.field}>
        <textarea
          ref={textareaRef}
          className={styles.textarea}
          value={value}
          onChange={(event) => onChange(event.target.value)}
          onKeyDown={handleKeyDown}
          placeholder={placeholderText}
          rows={1}
          disabled={disabled}
          aria-label={t('session.messageInput')}
        />
        <div className={styles.footer}>
          <div className={styles.tools}>
            <button
              type="button"
              className={styles.plus}
              onClick={onAttach}
              aria-label={attachText}
              title={attachText}
              disabled={disabled || !onAttach}
            >
              <PlusIcon size={16} />
            </button>
            {onModeChange ? (
              <span
                className={styles.modeSlot}
                data-disabled={modeDisabled ? 'true' : undefined}
              >
                <Select
                  size="sm"
                  value={mode}
                  items={modeItems}
                  onValueChange={(next) =>
                    onModeChange(next as SessionModeView)
                  }
                  disabled={modeDisabled}
                  aria-label={t('session.approvalMode')}
                />
              </span>
            ) : null}
            {onPlanningChange ? (
              <button
                type="button"
                className={styles.planToggle}
                data-active={planning ? 'true' : undefined}
                aria-pressed={planning}
                disabled={modeDisabled}
                onClick={() => onPlanningChange(!planning)}
                title={t('session.planBeforeExecuting')}
              >
                <ListChecksIcon size={13} />
                <span>{t('session.plan')}</span>
              </button>
            ) : null}
          </div>
          {busy ? (
            <button
              type="button"
              className={styles.stop}
              onClick={onStop}
              aria-label={t('session.stopGenerating')}
              title={t('session.stopGenerating')}
            >
              <StopIcon size={11} />
            </button>
          ) : (
            <button
              type="button"
              className={styles.send}
              onClick={submit}
              disabled={!canSubmit}
              aria-label={t('session.sendMessage')}
              title={t('session.send')}
            >
              <ArrowUpIcon size={15} />
            </button>
          )}
        </div>
      </Glass>
      {hint ? (
        <div className={styles.hintRow}>
          <span className={styles.hint}>{hint}</span>
        </div>
      ) : null}
    </div>
  )
}
