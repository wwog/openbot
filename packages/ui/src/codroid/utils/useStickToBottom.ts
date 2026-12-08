// 消息流贴底跟随。
//
// 规则：
// - 进入会话（挂载 / 切换 resetKey）时无条件停在最新消息；
// - 用户仍贴在底部时，新消息、流式增量、图片与代码块撑开的高度都继续跟随；
// - 用户主动向上翻阅后释放，不再抢滚动条；回到底部附近自动重新吸附。
//
// 滚动统一走 rAF 合并，流式 token 高频刷新时不会每一帧都强制同步布局。

import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'

/** 距底部小于该值视为「仍在底部」，避免抖动与 1px 误差。 */
const STICK_THRESHOLD = 96

export interface StickToBottomOptions {
  /**
   * 会话身份。变化时视为重新进入消息流：强制回到最新消息，
   * 例如在同一个机器人下切换不同会话。
   */
  resetKey?: string | null
  /** 关闭后不自动滚动（与 `autoScroll=false` 的旧语义一致）。 */
  enabled?: boolean
}

export interface StickToBottom {
  /** 挂到滚动容器上。 */
  scrollRef: (node: HTMLDivElement | null) => void
  /** 挂到内容元素上；它的尺寸变化（流式增长、图片加载）用于贴底跟随。 */
  contentRef: (node: HTMLDivElement | null) => void
  /** 内容变化后调用：仍贴底时在下一帧滚到底。 */
  follow: () => void
  /** 无条件贴底（例如用户刚发出消息）。 */
  snap: () => void
  /**
   * 释放贴底：用户主动跳转（导航轨）时调用，之后的内容增长不再抢滚动条，
   * 直到用户自己滚回底部。
   */
  release: () => void
  /** 滚动容器的事件回调。 */
  onScroll: () => void
  /** 当前是否钉在底部；用于「回到底部」浮标的显隐。 */
  pinned: boolean
  /** 无条件平滑回到底部；点击浮标时调用。 */
  jump: () => void
}

export function useStickToBottom({
  resetKey,
  enabled = true,
}: StickToBottomOptions = {}): StickToBottom {
  const scrollElRef = useRef<HTMLDivElement | null>(null)
  const stickRef = useRef(true)
  const frameRef = useRef<number | null>(null)
  // 空态时不渲染滚动容器；用 state 跟着 ref 变化，尺寸监听才能补挂上去。
  const [scrollEl, setScrollEl] = useState<HTMLDivElement | null>(null)
  const [contentEl, setContentEl] = useState<HTMLDivElement | null>(null)
  const [pinned, setPinned] = useState(true)

  const scrollRef = useCallback((node: HTMLDivElement | null) => {
    scrollElRef.current = node
    setScrollEl(node)
  }, [])

  const contentRef = useCallback((node: HTMLDivElement | null) => {
    setContentEl(node)
  }, [])

  const scrollToBottom = useCallback(() => {
    const list = scrollElRef.current
    if (!list) {
      return
    }
    list.scrollTop = list.scrollHeight
  }, [])

  const schedule = useCallback(() => {
    if (!enabled || !stickRef.current || frameRef.current !== null) {
      return
    }
    frameRef.current = window.requestAnimationFrame(() => {
      frameRef.current = null
      if (stickRef.current) {
        scrollToBottom()
      }
    })
  }, [enabled, scrollToBottom])

  const snap = useCallback(() => {
    stickRef.current = true
    if (frameRef.current !== null) {
      window.cancelAnimationFrame(frameRef.current)
      frameRef.current = null
    }
    scrollToBottom()
  }, [scrollToBottom])

  const follow = useCallback(() => {
    schedule()
  }, [schedule])

  const release = useCallback(() => {
    stickRef.current = false
    if (frameRef.current !== null) {
      window.cancelAnimationFrame(frameRef.current)
      frameRef.current = null
    }
  }, [])

  const onScroll = useCallback(() => {
    const list = scrollElRef.current
    if (!list) {
      return
    }
    const near =
      list.scrollHeight - list.scrollTop - list.clientHeight < STICK_THRESHOLD
    stickRef.current = near
    setPinned((current) => (current === near ? current : near))
  }, [])

  const jump = useCallback(() => {
    const list = scrollElRef.current
    if (!list) {
      return
    }
    stickRef.current = true
    setPinned(true)
    list.scrollTo({ top: list.scrollHeight, behavior: 'smooth' })
  }, [])

  // 进入消息流先同步贴底；下一帧再补一次，等字体与首屏布局稳定。
  useLayoutEffect(() => {
    if (!enabled) {
      return
    }
    stickRef.current = true
    scrollToBottom()
    const frame = window.requestAnimationFrame(() => {
      if (stickRef.current) {
        scrollToBottom()
      }
    })
    return () => window.cancelAnimationFrame(frame)
  }, [enabled, resetKey, scrollToBottom])

  useEffect(() => {
    if (!scrollEl || !contentEl) {
      return
    }
    const observer = new ResizeObserver(() => schedule())
    observer.observe(contentEl)
    // 容器自身尺寸变化（窗口缩放、输入框换行）同样会影响底部距离。
    observer.observe(scrollEl)
    return () => observer.disconnect()
  }, [scrollEl, contentEl, schedule])

  useEffect(
    () => () => {
      if (frameRef.current !== null) {
        window.cancelAnimationFrame(frameRef.current)
      }
    },
    [],
  )

  return { scrollRef, contentRef, follow, snap, release, onScroll, pinned, jump }
}
