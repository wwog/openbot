import type {
  CSSProperties,
  ReactNode,
  PointerEvent as ReactPointerEvent,
} from 'react'
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'
import type { AvatarView, PresenceStatus } from '../../model'
import { ConversationHeader } from '../ConversationHeader/ConversationHeader'
import styles from './RouteStack.module.css'

/** 推入/返回动画时长；比 CSS 里的 360ms 稍长，留出收尾余量。 */
const ANIM_MS = 400
/** 起手多少像素才算滑动，避免误触。 */
const DRAG_SLOP = 6
/** 滑动超过这个比例松手就返回。 */
const DISMISS_PROGRESS = 0.28

/**
 * 一页在顶部胶囊里登记的内容。
 *
 * 页面不画头部：路由栈用当前页的这份描述渲染唯一一枚胶囊，所以推入/返回时
 * 胶囊位置不动，只有内容和返回键在变。
 */
export interface RouteCapsule {
  title: string
  subtitle?: string
  avatar?: AvatarView
  avatarId?: string
  avatarName?: string
  status?: PresenceStatus
  /** 页面在胶囊里登记的操作区（例如项目页的「新建会话」）。 */
  actions?: ReactNode
  /** 有此回调时，身份区可点并显示信息键。 */
  onInfo?: () => void
}

export interface RoutePage {
  key: string
  node: ReactNode
  /**
   * 顶部胶囊内容。
   *
   * 可选：不需要身份栏的页面（例如根视图的空态）不登记，此时顶部不出现胶囊。
   * 只有压在别的页之上时才必须给出——否则返回键无处安放。
   */
  capsule?: RouteCapsule
  /**
   * 胶囊悬浮在页面之上，页面内容从它下面滚过（Telegram 会话页的做法）。
   *
   * 开启后页面拿到整个可视高度，需要自己按 `--route-header-h` 做顶部留白与
   * 滚动淡出；不开启时胶囊仍占据布局高度，页面从它下方开始。
   */
  overlayCapsule?: boolean
}

export interface RouteStackProps {
  /** 从底到顶的页面列表；最后一页是当前可见页。空数组 = 空视图。 */
  pages: RoutePage[]
  /**
   * 空视图内容：栈里一页都没有时渲染。
   *
   * 空视图不是路由层——没有页就没有胶囊，也没有返回键，它就只是一片区域。
   */
  empty?: ReactNode
  /** 返回（边缘滑动或键盘）。只有一页时不触发。 */
  onBack?: () => void
  className?: string
}

/**
 * 横向路由栈，行为对齐 Telegram。
 *
 * - 栈根直接展开，没有进入动画；只有压在已有页之上的推入才滑入。
 * - 每一页都在 DOM 里，栈越深，下层页越往左并压暗，形成连续视差。
 * - 返回时当前页滑出、下层页同时回位；被弹出的页在动画期间保持挂载。
 * - 左边缘拖动跟手，超过阈值松手返回。
 * - 顶部胶囊由栈渲染、内容来自当前页，返回键就在胶囊内侧。
 *
 * 整栈被替换（切标签）时不做滑入滑出：那是换了一棵路由树，不是推入。
 */
export function RouteStack({
  pages,
  empty,
  onBack,
  className,
}: RouteStackProps) {
  const stackRef = useRef<HTMLDivElement>(null)
  const pagesRef = useRef(pages)
  pagesRef.current = pages
  const previousRef = useRef<RoutePage[]>(pages)
  const detachRef = useRef<(() => void) | null>(null)

  const [entering, setEntering] = useState<string[]>([])
  const [exiting, setExiting] = useState<RoutePage[]>([])
  const [drag, setDrag] = useState<number | null>(null)
  /** 过渡期间关掉胶囊的实时模糊；比 `entering` 多活到动画结束。 */
  const [animating, setAnimating] = useState(false)
  const animTimer = useRef<number | null>(null)
  /** 每个退出页各自的清理定时器；快速连退时不能互相覆盖。 */
  const exitTimers = useRef<Map<string, number>>(new Map())
  /** 入栈的下一帧回调；卸载时取消，避免向已卸载组件提交状态。 */
  const enterFrames = useRef<Set<number>>(new Set())

  const pulseAnimating = useCallback(() => {
    setAnimating(true)
    if (animTimer.current !== null) {
      window.clearTimeout(animTimer.current)
    }
    animTimer.current = window.setTimeout(() => {
      animTimer.current = null
      setAnimating(false)
    }, ANIM_MS)
  }, [])

  const stopAnimating = useCallback(() => {
    if (animTimer.current !== null) {
      window.clearTimeout(animTimer.current)
      animTimer.current = null
    }
    setAnimating(false)
  }, [])

  useEffect(
    () => () => {
      if (animTimer.current !== null) {
        window.clearTimeout(animTimer.current)
      }
      for (const timer of exitTimers.current.values()) {
        window.clearTimeout(timer)
      }
      exitTimers.current.clear()
      for (const frame of enterFrames.current) {
        cancelAnimationFrame(frame)
      }
      enterFrames.current.clear()
    },
    [],
  )

  const signature = pages.map((page) => page.key).join('|')

  // 推入/返回的判定必须发生在首次绘制之前：新页的第一个 DOM 提交还没带上
  // `data-entering`，若在 useEffect（绘制之后）里才打标记，就会先露出最终位置
  // 再跳到屏幕外滑入——也就是「闪一下再划过来」。useLayoutEffect 在提交后、
  // 绘制前同步补标记并触发一次同步重渲染，首帧即停在屏幕外。
  useLayoutEffect(() => {
    const previous = previousRef.current
    const next = pagesRef.current
    previousRef.current = next

    const previousKeys = previous.map((page) => page.key)
    const nextKeys = next.map((page) => page.key)

    // 公共前缀就是「没动的那几层」；只有它之上的变化才是推入/返回。
    let shared = 0
    while (
      shared < previousKeys.length &&
      shared < nextKeys.length &&
      previousKeys[shared] === nextKeys[shared]
    ) {
      shared += 1
    }

    // 没有公共前缀 = 栈根被替换（首次进入或切标签）：直接展开，不做动画。
    if (shared === 0) {
      setEntering([])
      setExiting([])
      stopAnimating()
      return
    }

    const added = next.slice(shared).map((page) => page.key)
    const removed = previous.slice(shared)

    // 同层替换（换一个项目 / 换一个会话）不是推入或返回：两页一起动画会像
    // 交换，直接切换更干净。
    if (added.length > 0 && removed.length > 0) {
      setEntering([])
      setExiting([])
      stopAnimating()
      return
    }

    if (added.length > 0 || removed.length > 0) {
      pulseAnimating()
    }

    if (added.length > 0) {
      // 去重：同一 key 已经带标记时不要追加第二次，否则移除时会把两次都滤掉。
      setEntering((current) => {
        const next = [...current]
        for (const key of added) {
          if (!next.includes(key)) next.push(key)
        }
        return next
      })
      // 先让新页在屏幕外完成首次绘制，下一帧再回到栈内位置，过渡才会发生。
      const outer = requestAnimationFrame(() => {
        const inner = requestAnimationFrame(() => {
          enterFrames.current.delete(inner)
          enterFrames.current.delete(outer)
          setEntering((current) =>
            current.filter((key) => !added.includes(key)),
          )
        })
        enterFrames.current.add(inner)
      })
      enterFrames.current.add(outer)
    }

    if (removed.length > 0) {
      // 同一个页面可能在退出动画结束前再次被移除（快速返回再推入），
      // 先按 key 去重，避免同 key 渲染两次。
      setExiting((current) => [
        ...current.filter(
          (page) => !removed.some((gone) => gone.key === page.key),
        ),
        ...removed,
      ])
      // 每个退出页独立计时：连续返回时若共用一个定时器，先前弹出的页会
      // 因为 effect 清理而永远留在 DOM 里。
      for (const page of removed) {
        const existing = exitTimers.current.get(page.key)
        if (existing !== undefined) {
          window.clearTimeout(existing)
        }
        const timer = window.setTimeout(() => {
          exitTimers.current.delete(page.key)
          setExiting((current) =>
            current.filter((item) => item.key !== page.key),
          )
        }, ANIM_MS)
        exitTimers.current.set(page.key, timer)
      }
    }
  }, [signature, pulseAnimating, stopAnimating])

  // 路由变化时丢弃未完成的手势，避免进度卡在非 0/1 的值上。
  useEffect(() => {
    detachRef.current?.()
    detachRef.current = null
    setDrag(null)
  }, [signature])

  useEffect(() => () => detachRef.current?.(), [])

  const canGoBack = pages.length > 1 && Boolean(onBack)
  const top = pages[pages.length - 1]

  // Escape / Backspace 返回。
  useEffect(() => {
    if (!canGoBack || !onBack) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        onBack()
        return
      }
      if (event.key !== 'Backspace') return
      const target = event.target as HTMLElement | null
      const tag = target?.tagName?.toLowerCase()
      if (tag === 'input' || tag === 'textarea' || target?.isContentEditable)
        return
      event.preventDefault()
      onBack()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [canGoBack, onBack])

  const startDrag = useCallback(
    (event: ReactPointerEvent<HTMLDivElement>) => {
      if (event.button !== 0 || !canGoBack || !onBack) return
      event.preventDefault()
      const startX = event.clientX
      const width = stackRef.current?.clientWidth ?? 1
      let moved = false

      const onMove = (move: PointerEvent) => {
        const dx = move.clientX - startX
        if (!moved && Math.abs(dx) < DRAG_SLOP) return
        moved = true
        setDrag(Math.min(1, Math.max(0, dx / width)))
      }
      const finish = (clientX: number, cancelled: boolean) => {
        detach()
        setDrag(null)
        if (!moved || cancelled) return
        const progress = Math.min(1, Math.max(0, (clientX - startX) / width))
        if (progress > DISMISS_PROGRESS) onBack()
      }
      const onUp = (up: PointerEvent) => finish(up.clientX, false)
      const onCancel = (cancel: PointerEvent) => finish(cancel.clientX, true)
      function detach() {
        window.removeEventListener('pointermove', onMove)
        window.removeEventListener('pointerup', onUp)
        window.removeEventListener('pointercancel', onCancel)
      }

      detachRef.current?.()
      detachRef.current = detach
      window.addEventListener('pointermove', onMove)
      window.addEventListener('pointerup', onUp)
      window.addEventListener('pointercancel', onCancel)
      setDrag(0)
    },
    [canGoBack, onBack],
  )

  const style = {
    '--drag': drag ?? 0,
  } as CSSProperties
  const topIndex = pages.length - 1
  // 顶部只在「这一页登记了胶囊」或「需要返回键」时存在。根视图通常两者都没有，
  // 于是它就是一整页，不带任何多余的身份栏。
  // 没有任何页就没有胶囊：空视图不注册内容，也不该长出一个头部。
  const showHeader = Boolean(top) && (Boolean(top?.capsule) || canGoBack)

  // 退出页必须在「移除它的那次提交」里就出现。
  //
  // `exiting` 由 layout effect 写入，但 effect 运行时 React 已经把被移除的节点
  // 从 DOM 删掉了；等 effect 触发下一次渲染再补回来，只会重新挂载一个新节点，
  // 过渡从屏幕外的 100% 开始而不是从当前位置开始。这里在渲染期拿上一帧的
  // pages 计算被移除的页，让同一个 key 第一次提交就落到退出槽位，React 才会
  // 复用原来的 DOM 节点。
  const previousPages = previousRef.current
  let sharedPrefix = 0
  while (
    sharedPrefix < previousPages.length &&
    sharedPrefix < pages.length &&
    previousPages[sharedPrefix].key === pages[sharedPrefix].key
  ) {
    sharedPrefix += 1
  }
  const renderAdded = pages.length - sharedPrefix
  const renderRemoved =
    sharedPrefix > 0 && renderAdded === 0
      ? previousPages.slice(sharedPrefix)
      : []
  // 已经回到 pages 里的 key 不再重复渲染；其余退出页保留到动画结束。
  const liveKeys = new Set(pages.map((page) => page.key))
  const exitingKeys = new Set(exiting.map((page) => page.key))
  const exitingPages = [
    ...exiting.filter((page) => !liveKeys.has(page.key)),
    ...renderRemoved.filter(
      (page) => !liveKeys.has(page.key) && !exitingKeys.has(page.key),
    ),
  ]

  return (
    <div
      className={[styles.stack, className ?? ''].filter(Boolean).join(' ')}
      style={style}
      data-dragging={drag !== null ? 'true' : undefined}
      data-animating={animating || drag !== null ? 'true' : undefined}
      data-overlay-capsule={
        showHeader && (top?.overlayCapsule ?? false) ? 'true' : undefined
      }
    >
      {showHeader && top ? (
        <ConversationHeader
          className={styles.header}
          title={top.capsule?.title ?? ''}
          subtitle={top.capsule?.subtitle}
          avatar={top.capsule?.avatar}
          avatarId={top.capsule?.avatarId ?? top.key}
          avatarName={top.capsule?.avatarName}
          status={top.capsule?.status}
          actions={top.capsule?.actions}
          onInfo={top.capsule?.onInfo}
          onBack={canGoBack ? onBack : undefined}
          animating={animating || drag !== null}
        />
      ) : null}

      <div ref={stackRef} className={styles.viewport}>
        {pages.length === 0 ? (
          <div className={styles.empty}>{empty}</div>
        ) : null}

        {/* 正常页与退出页放在同一个 keyed 子节点数组里：同一个 key 由 React
            复用同一个 DOM 节点，退出时只是把 transform 改到 `100%`，过渡才会
            从当前位移连续播放。拆成两个数组时 React 按 child slot 对账，离开
            pages 的页会被卸载再挂载，首次样式即为屏幕外，看起来像突然消失。 */}
        {[
          ...pages.map((page, index) => {
            const behind = Math.min(topIndex - index, 2)
            return (
              <div
                key={page.key}
                className={styles.page}
                style={{ zIndex: index }}
                data-behind={behind}
                data-entering={entering.includes(page.key) ? 'true' : undefined}
              >
                {page.node}
              </div>
            )
          }),
          // 退出页压在正常页之上，但保持 behind=0（没有下层压暗）。
          ...exitingPages.map((page, index) => (
            <div
              key={page.key}
              className={styles.page}
              style={{ zIndex: 40 + index }}
              data-behind={0}
              data-exiting="true"
            >
              {page.node}
            </div>
          )),
        ]}

        {canGoBack ? (
          <div
            className={styles.edge}
            aria-hidden="true"
            onPointerDown={startDrag}
          />
        ) : null}
      </div>
    </div>
  )
}
