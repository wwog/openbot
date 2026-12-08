// 底部导航：glissé TabBar 的薄封装。
//
// 选中块的弹簧、透镜与拖动跟手全部来自 components/base 的 TabBar；这里只
// 负责把 Codroid 的图标集合接进去，并保留原来的 props 形状（items / active /
// onSelect），让侧栏调用方不用改。
//
// 与旧实现相比少了两样东西，都是刻意去掉的：
// - 自绘的液态玻璃胶囊与拖动跟手 —— TabBar 已经是玻璃条 + 透镜；
// - 每个标签的自定义点击动效 —— 统一由 base 的按压与透镜反馈承担。

import type { ComponentType } from 'react'
import { useLayoutEffect, useRef, useState } from 'react'
import { ChatIcon, FolderIcon, SettingsIcon } from '../../icons'
import type { BottomNavIcon } from '../../model'
import { TabBar } from '../base'
import styles from './BottomNav.module.css'

const NAV_ICONS: Record<BottomNavIcon, ComponentType<{ size?: number }>> = {
  chat: ChatIcon,
  folder: FolderIcon,
  settings: SettingsIcon,
}

export interface BottomNavProps {
  items: Array<{
    id: string
    /** 供屏幕阅读器与悬浮提示；标签图标已在 bar 内。 */
    label: string
    icon: BottomNavIcon
    badge?: number
  }>
  active: string
  onSelect: (id: string) => void
  className?: string
}

/**
 * 底部导航条。
 *
 * 宽度取侧栏的 75%，三个槽位等分。glissé 的选中块静态位置由
 * `--lg-tab-width` 画，动态拖拽用 `clientWidth / items.length`；两者必须
 * 相等，所以这里测量真实宽度后写回变量（只写一次，避免反馈环）。
 */
export function BottomNav({
  items,
  active,
  onSelect,
  className,
}: BottomNavProps) {
  // glissé 的 TabBar 是否等分取决于 clientWidth 与 --lg-tab-width 一致。
  // 测量 .nav 的宽度（不受 TabBar 自身内容影响），据此算 bar 宽与槽宽，
  // 两者都写成像素内联样式，彻底断开「写变量 → 内容变宽 → 再测量」的环。
  const navRef = useRef<HTMLElement>(null)
  const [metrics, setMetrics] = useState<{ width: number; slot: number } | null>(
    null,
  )

  useLayoutEffect(() => {
    const node = navRef.current
    if (!node) return
    const measure = () => {
      const style = getComputedStyle(node)
      const padLeft = parseFloat(style.paddingLeft) || 0
      const padRight = parseFloat(style.paddingRight) || 0
      // 只读 .nav 的宽度，绝不读 TabBar 自己的尺寸：TabBar 的宽度由这里写，
      // 反过来读它就会形成「写窄 → 观测到更窄 → 再写窄」的收缩环。
      const available = node.clientWidth - padLeft - padRight
      if (available <= 0) return
      const width = Math.round(available * 0.75)
      // TabBar 的内边距是 CSS 常量（glissé 的 --lg-tab-inset = 4px），
      // 用常量算槽宽，不依赖首帧布局。
      const slot = (width - 8) / Math.max(1, items.length)
      setMetrics((current) =>
        current &&
        current.width === width &&
        Math.abs(current.slot - slot) < 0.5
          ? current
          : { width, slot },
      )
    }
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(node)
    // 侧栏宽度可能由父级在首帧之后写入（settings 加载完才有真实值），
    // 而 ResizeObserver 只报元素自身尺寸变化；再补两次下一帧测量兜住这种
    // 「父级变宽但本元素在同一帧内还没被观测到」的情况。
    let frame = requestAnimationFrame(() => {
      measure()
      frame = requestAnimationFrame(measure)
    })
    return () => {
      cancelAnimationFrame(frame)
      observer.disconnect()
    }
  }, [items.length])

  return (
    <nav
      ref={navRef}
      className={[styles.nav, className].filter(Boolean).join(' ')}
      aria-label="Main"
    >
      <TabBar
        className={styles.bar}
        style={
          metrics
            ? {
                width: `${metrics.width}px`,
                ['--lg-tab-width' as string]: `${metrics.slot}px`,
              }
            : undefined
        }
        value={active}
        onValueChange={onSelect}
        items={items.map((item) => {
          const Icon = NAV_ICONS[item.icon] ?? ChatIcon
          return {
            value: item.id,
            label: item.label,
            icon: <Icon size={20} />,
          }
        })}
      />
    </nav>
  )
}
