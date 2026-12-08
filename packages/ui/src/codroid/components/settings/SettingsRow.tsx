import type { ReactNode } from 'react'
import { ChevronRightIcon } from '../../icons'
import { RippleLayer } from '../Ripple/RippleLayer'
import { useRipple } from '../Ripple/useRipple'
import styles from './SettingsRow.module.css'

export interface SettingsRowProps {
  label: string
  /** 行首图标；侧栏导航用同一套 14px 线性图标。 */
  icon?: ReactNode
  value?: string
  detail?: string
  accessory?: ReactNode
  onClick?: () => void
  /** 当前分区；用整行底色表示选中，而不是勾选标记。 */
  selected?: boolean
  /** 可点击行是否显示雪佛龙，侧栏导航可关闭。 */
  chevron?: boolean
  disabled?: boolean
  destructive?: boolean
  className?: string
}

/** 44px 设置行；可点击时显示 12px 雪佛龙，可附带控件或文字值。 */
export function SettingsRow({
  label,
  icon,
  value,
  detail,
  accessory,
  onClick,
  selected = false,
  chevron = true,
  disabled = false,
  destructive = false,
  className,
}: SettingsRowProps) {
  const { ripples, spawnRipple } = useRipple()

  const classes = [
    styles.row,
    disabled ? styles.disabled : '',
    destructive ? styles.destructive : '',
    className ?? '',
  ]
    .filter(Boolean)
    .join(' ')

  const content = (
    <>
      {icon ? (
        <span className={styles.icon} aria-hidden="true">
          {icon}
        </span>
      ) : null}
      <span className={styles.label}>{label}</span>
      {value || detail ? (
        <span className={styles.valueWrap}>
          {value ? <span className={styles.value}>{value}</span> : null}
          {detail ? <span className={styles.detail}>{detail}</span> : null}
        </span>
      ) : null}
      {accessory ? <span className={styles.accessory}>{accessory}</span> : null}
      {onClick && chevron ? (
        <span className={styles.chevron} aria-hidden="true">
          <ChevronRightIcon size={12} />
        </span>
      ) : null}
    </>
  )

  if (onClick) {
    return (
      <button
        type="button"
        className={classes}
        data-selected={selected ? 'true' : undefined}
        aria-current={selected ? 'page' : undefined}
        onClick={onClick}
        onPointerDown={spawnRipple}
        disabled={disabled}
      >
        <RippleLayer ripples={ripples} />
        {content}
      </button>
    )
  }

  return (
    <div
      className={classes}
      data-selected={selected ? 'true' : undefined}
      aria-disabled={disabled || undefined}
    >
      {content}
    </div>
  )
}
