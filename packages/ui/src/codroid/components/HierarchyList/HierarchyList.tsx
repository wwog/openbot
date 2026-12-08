import type {
  CSSProperties,
  MouseEvent as ReactMouseEvent,
  PointerEvent as ReactPointerEvent,
} from 'react'
import { Fragment, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { t, useI18n } from '../../i18n'
import type { MessageKey } from '../../i18n/messages'
import type {
  BotView,
  ProjectView,
  SessionView,
  SidebarSectionId,
} from '../../model'
import { BotRow } from '../BotRow/BotRow'
import { FreeSessionsRow } from '../FreeSessionsRow/FreeSessionsRow'
import { ProjectRow } from '../ProjectRow/ProjectRow'
import { SectionHeader } from '../SectionHeader/SectionHeader'
import { SessionRow } from '../SessionRow/SessionRow'
import styles from './HierarchyList.module.css'

const DEFAULT_ORDER: SidebarSectionId[] = ['bots', 'projects', 'free']

/** 无标题模式下自由会话组的展开行键；受控展开时由外部使用同一个 id。 */
export const FREE_SESSIONS_ROW_ID = '__free_sessions__'

const SECTION_TITLE_KEYS: Record<SidebarSectionId, MessageKey> = {
  bots: 'sidebar.bots',
  projects: 'sidebar.projects',
  free: 'project.freeSessions',
}

function normalizeExplicitOrder(order: SidebarSectionId[]): SidebarSectionId[] {
  return order.filter(
    (id, index) => DEFAULT_ORDER.includes(id) && order.indexOf(id) === index,
  )
}

function normalizeOrder(order: SidebarSectionId[]): SidebarSectionId[] {
  const unique = order.filter(
    (id, index) => DEFAULT_ORDER.includes(id) && order.indexOf(id) === index,
  )
  for (const id of DEFAULT_ORDER) {
    if (!unique.includes(id)) unique.push(id)
  }
  return unique
}

/**
 * 只把用户直接可见的会话计入分组未读：执行子会话（有 parentId）和机器人调度
 * 会话（有 dispatchedByBotId）仍显示自己的圆点，但不能点亮父分组的汇总圆点。
 */
function isRootUserSession(session: SessionView): boolean {
  return !session.parentId && !session.dispatchedByBotId
}

interface DotPosition {
  x: number
  y: number
}

interface PendingDotFlight {
  kind: 'project' | 'free'
  key: string
  direction: 'expand' | 'collapse'
  sources: Array<DotPosition & { id: string }>
  sessionIds: string[]
}

interface FlightDot extends DotPosition {
  key: string
  dx: number
  dy: number
}

interface DotFlight {
  dots: FlightDot[]
  hideProject?: string
  hideFree: boolean
  hideSessions: string[]
}

function dotCenter(key: string): DotPosition | null {
  if (typeof document === 'undefined') {
    return null
  }
  const element = document.querySelector<HTMLElement>(
    `[data-unread-dot="${key}"]`,
  )
  if (!element) {
    return null
  }
  const rect = element.getBoundingClientRect()
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 }
}

function flightDuration(): number {
  if (
    typeof window !== 'undefined' &&
    window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
  ) {
    return 20
  }
  return 380
}

export interface HierarchyListProps {
  bots: BotView[]
  /** 全部项目；机器人分区按 botId 取子集。 */
  projects: ProjectView[]
  /**
   * 顶部「项目」分区只列未归属机器人的项目。
   *
   * 默认从 `projects` 里过滤 `botId === ''`，避免已归到机器人下的项目
   * 在层级列表里出现两次。
   */
  rootProjects?: ProjectView[]
  /** 自由会话（projectId 为 null）。 */
  sessions: SessionView[]
  sectionOrder?: SidebarSectionId[]
  /** 不渲染分区标题的分区；内容直接平铺，适合「项目就是分组」的列表。 */
  headerlessSections?: SidebarSectionId[]
  onSectionOrderChange?: (order: SidebarSectionId[]) => void
  collapsedSections?: SidebarSectionId[]
  onSectionToggle?: (id: SidebarSectionId, collapsed: boolean) => void
  expandedRows?: Record<string, boolean>
  onToggleRow?: (id: string, expanded: boolean) => void
  activeBotId?: string
  activeSessionId?: string
  onSelectBot?: (bot: BotView) => void
  onSelectSession?: (session: SessionView) => void
  /** 机器人行右键菜单。 */
  onBotContextMenu?: (bot: BotView, event: ReactMouseEvent<HTMLElement>) => void
  /** 会话行右键菜单（项目内与自由会话共用）。 */
  onSessionContextMenu?: (
    session: SessionView,
    event: ReactMouseEvent<HTMLElement>,
  ) => void
  /** 会话行 hover 归档；不传则不显示归档按钮。 */
  onArchiveSession?: (session: SessionView) => void
  /** 项目行右键菜单；管理动作从这里进。 */
  onProjectContextMenu?: (
    project: ProjectView,
    event: ReactMouseEvent<HTMLElement>,
  ) => void
  /** 项目行 hover 齿轮：打开项目主页 / 默认配置。 */
  onProjectSettings?: (project: ProjectView) => void
  /** 项目行尾的「新建会话」按钮；不传则不显示。 */
  onCreateSession?: (project: ProjectView) => void
  /** 无标题自由会话组行尾的「新建会话」；不传则不显示。 */
  onCreateFreeSession?: () => void
  emptyLabel?: string
  className?: string
}

/**
 * 会话层级：机器人 → 项目 → 会话，外加独立的项目与自由会话分区。
 * 分区标题可用指针拖动排序，也支持 Alt + 方向键；行级展开为受控或内部状态。
 * 传入 `headerlessSections` 时，这些分区不渲染标题，内容直接平铺——项目本身
 * 就是收纳组，此时自由会话也变成一个与项目同构的可折叠分组。
 */
export function HierarchyList({
  bots,
  projects,
  rootProjects,
  sessions,
  sectionOrder,
  headerlessSections,
  onSectionOrderChange,
  collapsedSections,
  onSectionToggle,
  expandedRows,
  onToggleRow,
  activeBotId,
  activeSessionId,
  onSelectBot,
  onSelectSession,
  onBotContextMenu,
  onSessionContextMenu,
  onArchiveSession,
  onProjectContextMenu,
  onProjectSettings,
  onCreateSession,
  onCreateFreeSession,
  emptyLabel = t('project.noFreeSessions'),
  className,
}: HierarchyListProps) {
  const { t: translate } = useI18n()
  const sectionTitle = (id: SidebarSectionId) =>
    translate(SECTION_TITLE_KEYS[id])
  const [internalOrder, setInternalOrder] =
    useState<SidebarSectionId[]>(DEFAULT_ORDER)
  const [internalCollapsed, setInternalCollapsed] = useState<
    SidebarSectionId[]
  >([])
  const [dotFlight, setDotFlight] = useState<DotFlight | null>(null)
  const pendingFlight = useRef<PendingDotFlight | null>(null)
  const flightTimer = useRef<number | null>(null)
  const [internalExpanded, setInternalExpanded] = useState<
    Record<string, boolean>
  >(() => {
    const firstBot = bots[0]
    const firstProject = firstBot
      ? projects.find((project) => project.botId === firstBot.id)
      : undefined
    return {
      ...(firstBot ? { [firstBot.id]: true } : {}),
      ...(firstProject ? { [firstProject.id]: true } : {}),
    }
  })

  const dragIdRef = useRef<SidebarSectionId | null>(null)
  const dragOverRef = useRef<SidebarSectionId | null>(null)
  const [dragState, setDragState] = useState<{
    id: SidebarSectionId
    over: SidebarSectionId
  } | null>(null)

  // 显式传入 sectionOrder 时只渲染该子集；内部默认顺序仍补齐全部分区。
  const order = sectionOrder
    ? normalizeExplicitOrder(sectionOrder)
    : normalizeOrder(internalOrder)
  const collapsedList = collapsedSections ?? internalCollapsed
  const root = rootProjects ?? projects.filter((project) => !project.botId)
  // 自由会话组在无标题模式下始终可见，用户需要一个可收纳的落点。
  const freeGroupHeaderless = Boolean(headerlessSections?.includes('free'))
  // 没有内容的项目 / 自由会话分区直接隐藏，避免空标题制造噪音。
  const visibleOrder = order.filter((id) => {
    if (
      id === 'projects' &&
      root.length === 0 &&
      !headerlessSections?.includes('projects')
    ) {
      return false
    }
    if (id === 'free' && sessions.length === 0 && !freeGroupHeaderless)
      return false
    return true
  })

  const isCollapsed = (id: SidebarSectionId) => collapsedList.includes(id)
  const isExpanded = (id: string) =>
    expandedRows ? Boolean(expandedRows[id]) : Boolean(internalExpanded[id])

  const toggleSection = (id: SidebarSectionId) => {
    const next = !isCollapsed(id)
    if (!collapsedSections) {
      setInternalCollapsed((current) =>
        next ? [...current, id] : current.filter((item) => item !== id),
      )
    }
    onSectionToggle?.(id, next)
  }

  // 非受控时同样允许同时展开多行：点击已展开的行只收起它自己。
  const toggleRow = (id: string) => {
    const next = !isExpanded(id)
    if (expandedRows) {
      onToggleRow?.(id, next)
    } else {
      setInternalExpanded((current) => {
        if (current[id]) {
          const rest = { ...current }
          delete rest[id]
          return rest
        }
        return { ...current, [id]: true }
      })
    }
  }

  const unreadIds = (list: SessionView[]): string[] =>
    list
      .filter(
        (session) => isRootUserSession(session) && (session.unread ?? 0) > 0,
      )
      .map((session) => session.id)

  const cancelFlight = () => {
    if (flightTimer.current !== null) {
      window.clearTimeout(flightTimer.current)
      flightTimer.current = null
    }
    setDotFlight(null)
  }

  const startFlight = (
    kind: 'project' | 'free',
    key: string,
    direction: 'expand' | 'collapse',
    sessionIds: string[],
  ) => {
    cancelFlight()
    if (sessionIds.length === 0) {
      return
    }
    if (direction === 'expand') {
      const source = dotCenter(kind === 'project' ? `project:${key}` : 'free')
      if (!source) {
        return
      }
      pendingFlight.current = {
        kind,
        key,
        direction,
        sources: [{ id: key, ...source }],
        sessionIds,
      }
      return
    }
    const sources = sessionIds
      .map((id) => {
        const center = dotCenter(`session:${id}`)
        return center ? { id, ...center } : null
      })
      .filter((item): item is { id: string } & DotPosition => item !== null)
    if (sources.length === 0) {
      return
    }
    pendingFlight.current = { kind, key, direction, sources, sessionIds }
  }

  const toggleProject = (project: ProjectView) => {
    const expanded = isExpanded(project.id)
    startFlight(
      'project',
      project.id,
      expanded ? 'collapse' : 'expand',
      unreadIds(project.sessions),
    )
    toggleRow(project.id)
  }

  const toggleFreeGroup = () => {
    const expanded = sessions.length > 0 && isExpanded(FREE_SESSIONS_ROW_ID)
    startFlight(
      'free',
      'free',
      expanded ? 'collapse' : 'expand',
      unreadIds(sessions),
    )
    toggleRow(FREE_SESSIONS_ROW_ID)
  }

  // 展开 / 收起的迷雾在 DOM 更新后测量目标位置；项目行收起时圆点落点
  // 在组上，展开时落点在每个未读会话上，多会话就是多条克隆轨迹。
  useLayoutEffect(() => {
    const pending = pendingFlight.current
    if (!pending) {
      return
    }
    pendingFlight.current = null
    const dots: FlightDot[] = []
    if (pending.direction === 'expand') {
      const source = pending.sources[0]
      for (const id of pending.sessionIds) {
        const target = dotCenter(`session:${id}`)
        if (!target) {
          continue
        }
        dots.push({
          key: `${pending.key}:${id}`,
          x: source.x,
          y: source.y,
          dx: target.x - source.x,
          dy: target.y - source.y,
        })
      }
    } else {
      const target = dotCenter(
        pending.kind === 'project' ? `project:${pending.key}` : 'free',
      )
      if (!target) {
        return
      }
      pending.sources.forEach((source, index) => {
        dots.push({
          key: `${pending.key}:${source.id}:${index}`,
          x: source.x,
          y: source.y,
          dx: target.x - source.x,
          dy: target.y - source.y,
        })
      })
    }
    if (dots.length === 0) {
      return
    }
    if (flightTimer.current !== null) {
      window.clearTimeout(flightTimer.current)
    }
    setDotFlight({
      dots,
      hideProject: pending.kind === 'project' ? pending.key : undefined,
      hideFree: pending.kind === 'free',
      hideSessions: pending.sessionIds,
    })
    flightTimer.current = window.setTimeout(() => {
      flightTimer.current = null
      setDotFlight(null)
    }, flightDuration())
  })

  useEffect(
    () => () => {
      if (flightTimer.current !== null) {
        window.clearTimeout(flightTimer.current)
      }
    },
    [],
  )

  const commitOrder = (next: SidebarSectionId[]) => {
    if (!sectionOrder) setInternalOrder(next)
    onSectionOrderChange?.(next)
  }

  const moveSection = (id: SidebarSectionId, direction: -1 | 1) => {
    const index = order.indexOf(id)
    const target = index + direction
    if (index < 0 || target < 0 || target >= order.length) return
    const next = [...order]
    next[index] = order[target]
    next[target] = id
    commitOrder(next)
  }

  const handleDragStart = (
    id: SidebarSectionId,
    event: ReactPointerEvent<HTMLButtonElement>,
  ) => {
    event.currentTarget.setPointerCapture(event.pointerId)
    dragIdRef.current = id
    dragOverRef.current = id
    setDragState({ id, over: id })
  }

  const handleDragMove = (event: ReactPointerEvent<HTMLButtonElement>) => {
    const from = dragIdRef.current
    if (!from) return
    const element = document.elementFromPoint(event.clientX, event.clientY)
    const target = element
      ?.closest<HTMLElement>('[data-section-key]')
      ?.getAttribute('data-section-key') as SidebarSectionId | null
    if (!target || !DEFAULT_ORDER.includes(target)) return
    if (dragOverRef.current === target) return
    dragOverRef.current = target
    setDragState({ id: from, over: target })
  }

  const handleDragEnd = () => {
    const from = dragIdRef.current
    const over = dragOverRef.current
    dragIdRef.current = null
    dragOverRef.current = null
    setDragState(null)
    if (!from || !over || from === over) return
    const next = order.filter((id) => id !== from)
    const targetIndex = next.indexOf(over)
    next.splice(targetIndex < 0 ? next.length : targetIndex, 0, from)
    commitOrder(next)
  }

  const renderProject = (project: ProjectView, depth: number) => {
    const expanded = isExpanded(project.id)
    const hasChildren = project.sessions.length > 0
    return (
      <Fragment key={project.id}>
        <ProjectRow
          project={project}
          depth={depth}
          expanded={expanded}
          onToggle={() => toggleProject(project)}
          hideUnreadDot={dotFlight?.hideProject === project.id}
          onAdd={onCreateSession ? () => onCreateSession(project) : undefined}
          onSettings={
            onProjectSettings ? () => onProjectSettings(project) : undefined
          }
          onContextMenu={
            onProjectContextMenu
              ? (event) => onProjectContextMenu(project, event)
              : undefined
          }
        />
        {hasChildren && expanded ? (
          <div className={styles.children}>
            {project.sessions.map((session) => (
              <SessionRow
                key={session.id}
                session={session}
                depth={depth + 1}
                selected={session.id === activeSessionId}
                hideUnreadDot={dotFlight?.hideSessions.includes(session.id)}
                onSelect={() => onSelectSession?.(session)}
                onArchive={
                  onArchiveSession ? () => onArchiveSession(session) : undefined
                }
                onContextMenu={
                  onSessionContextMenu
                    ? (event) => onSessionContextMenu(session, event)
                    : undefined
                }
              />
            ))}
          </div>
        ) : null}
      </Fragment>
    )
  }

  const sectionBody = (id: SidebarSectionId) => {
    if (id === 'bots') {
      return bots.map((bot) => {
        const botProjects = projects.filter(
          (project) => project.botId === bot.id,
        )
        const expanded = isExpanded(bot.id)
        const hasChildren = botProjects.length > 0
        return (
          <Fragment key={bot.id}>
            <BotRow
              bot={bot}
              depth={0}
              expanded={expanded}
              expandable={hasChildren}
              selected={bot.id === activeBotId}
              onToggle={() => toggleRow(bot.id)}
              onSelect={() => onSelectBot?.(bot)}
              onContextMenu={
                onBotContextMenu
                  ? (event) => onBotContextMenu(bot, event)
                  : undefined
              }
            />
            {hasChildren && expanded ? (
              <div className={styles.children}>
                {botProjects.map((project) => renderProject(project, 1))}
              </div>
            ) : null}
          </Fragment>
        )
      })
    }

    if (id === 'projects') {
      return root.map((project) => renderProject(project, 0))
    }

    // 无标题模式：自由会话自己也成为一个可折叠分组，与项目同构。
    if (freeGroupHeaderless) {
      // 有成员才可展开；没有成员时只剩一行「自由会话」和它的 +。
      const expanded = sessions.length > 0 && isExpanded(FREE_SESSIONS_ROW_ID)
      return (
        <Fragment>
          <FreeSessionsRow
            expanded={expanded}
            count={sessions.length}
            unread={
              !expanded &&
              sessions.some(
                (session) =>
                  isRootUserSession(session) && (session.unread ?? 0) > 0,
              )
            }
            hideUnreadDot={dotFlight?.hideFree}
            onToggle={toggleFreeGroup}
            onAdd={onCreateFreeSession}
          />
          {expanded ? (
            <div className={styles.children}>
              {sessions.map((session) => (
                <SessionRow
                  key={session.id}
                  session={session}
                  depth={1}
                  selected={session.id === activeSessionId}
                  hideUnreadDot={dotFlight?.hideSessions.includes(session.id)}
                  onSelect={() => onSelectSession?.(session)}
                  onArchive={
                    onArchiveSession
                      ? () => onArchiveSession(session)
                      : undefined
                  }
                  onContextMenu={
                    onSessionContextMenu
                      ? (event) => onSessionContextMenu(session, event)
                      : undefined
                  }
                />
              ))}
            </div>
          ) : null}
        </Fragment>
      )
    }

    if (sessions.length === 0) {
      return <p className={styles.emptyHint}>{emptyLabel}</p>
    }

    return sessions.map((session) => (
      <SessionRow
        key={session.id}
        session={session}
        depth={0}
        selected={session.id === activeSessionId}
        onSelect={() => onSelectSession?.(session)}
        onArchive={
          onArchiveSession ? () => onArchiveSession(session) : undefined
        }
        onContextMenu={
          onSessionContextMenu
            ? (event) => onSessionContextMenu(session, event)
            : undefined
        }
      />
    ))
  }

  const countOf = (id: SidebarSectionId) => {
    if (id === 'bots') return bots.length
    if (id === 'projects') return root.length
    return sessions.length
  }

  return (
    <nav
      className={[styles.list, className ?? ''].filter(Boolean).join(' ')}
      aria-label={translate('project.sessionHierarchy')}
    >
      {visibleOrder.map((id) => {
        const collapsed = isCollapsed(id)
        const body = (
          <div
            className={styles.body}
            role="tree"
            aria-label={sectionTitle(id)}
          >
            {sectionBody(id)}
          </div>
        )
        // 无标题分区直接平铺内容；项目本身就是分组，不再套一层「项目」。
        if (headerlessSections?.includes(id)) {
          return (
            <section key={id} className={styles.section}>
              {body}
            </section>
          )
        }
        return (
          <section
            key={id}
            className={styles.section}
            data-collapsed={collapsed ? 'true' : undefined}
          >
            <SectionHeader
              sectionKey={id}
              title={sectionTitle(id)}
              count={countOf(id)}
              collapsed={collapsed}
              onToggle={() => toggleSection(id)}
              dragging={dragState?.id === id}
              dropTarget={Boolean(
                dragState && dragState.id !== id && dragState.over === id,
              )}
              onDragStart={(event) => handleDragStart(id, event)}
              onDragMove={handleDragMove}
              onDragEnd={handleDragEnd}
              onMove={(direction) => moveSection(id, direction)}
            />
            {collapsed ? null : body}
          </section>
        )
      })}
      {dotFlight && typeof document !== 'undefined'
        ? createPortal(
            <div className={styles.flightLayer} aria-hidden="true">
              {dotFlight.dots.map((dot) => (
                <span
                  key={dot.key}
                  className={styles.flightDot}
                  style={
                    {
                      left: dot.x,
                      top: dot.y,
                      '--dx': `${dot.dx}px`,
                      '--dy': `${dot.dy}px`,
                    } as CSSProperties
                  }
                />
              ))}
            </div>,
            document.querySelector('.appRoot') ?? document.body,
          )
        : null}
    </nav>
  )
}
