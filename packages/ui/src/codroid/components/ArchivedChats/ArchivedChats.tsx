// 已归档的聊天：设置页里按项目分组浏览、搜索、恢复或永久删除归档会话。
//
// 搜索与项目筛选都是组件内部的展示状态，不落盘；数据与操作全部由渲染层的
// 设置页通过 props 注入。

import type { ReactElement } from 'react'
import { useMemo, useState } from 'react'
import { FolderIcon } from '../../icons'
import { useI18n } from '../../i18n'
import { formatClock, formatDayLabel } from '../../utils/format'
import { SearchField } from '../base-controls'
import { SelectMenu } from '../SelectMenu/SelectMenu'
import styles from './ArchivedChats.module.css'

export interface ArchivedChatItem {
  id: string
  title: string
  updatedAt: number
  projectId?: string | null
  projectName?: string
}

export interface ArchivedChatsViewProps {
  items: ArchivedChatItem[]
  projects: Array<{ id: string; name: string }>
  loading: boolean
  onRestore?: (id: string) => void
  onDelete?: (id: string) => void
}

interface ArchivedGroup {
  key: string
  name: string
  items: ArchivedChatItem[]
}

const NO_PROJECT = '__none__'

/**
 * 已归档聊天视图。
 *
 * 会话先按项目分组，组内与组间都按最近更新倒序；搜索同时匹配会话标题和项目
 * 名称，项目下拉只按项目 id 过滤。
 */
export function ArchivedChatsView({
  items,
  projects,
  loading,
  onRestore,
  onDelete,
}: ArchivedChatsViewProps): ReactElement {
  const { t, tn, locale } = useI18n()
  const [query, setQuery] = useState('')
  const [chatFilter, setChatFilter] = useState('')
  const [projectFilter, setProjectFilter] = useState('')

  const projectNameById = useMemo(() => {
    const map = new Map<string, string>()
    for (const project of projects) {
      map.set(project.id, project.name)
    }
    return map
  }, [projects])

  const groups = useMemo<ArchivedGroup[]>(() => {
    const keyword = query.trim().toLowerCase()
    const buckets = new Map<string, ArchivedGroup>()

    for (const item of items) {
      const projectId = item.projectId ?? null
      if (chatFilter === 'project' && !projectId) {
        continue
      }
      if (chatFilter === 'free' && projectId) {
        continue
      }
      if (projectFilter && projectId !== projectFilter) {
        continue
      }
      const projectName =
        item.projectName ??
        (projectId ? projectNameById.get(projectId) : undefined) ??
        projectId ??
        t('settings.archivedNoProject')
      if (
        keyword &&
        !item.title.toLowerCase().includes(keyword) &&
        !projectName.toLowerCase().includes(keyword)
      ) {
        continue
      }
      const key = projectId ?? NO_PROJECT
      const group = buckets.get(key) ?? { key, name: projectName, items: [] }
      group.items.push(item)
      buckets.set(key, group)
    }

    const result = [...buckets.values()]
    for (const group of result) {
      group.items.sort((a, b) => b.updatedAt - a.updatedAt)
    }
    result.sort(
      (a, b) => (b.items[0]?.updatedAt ?? 0) - (a.items[0]?.updatedAt ?? 0),
    )
    return result
  }, [items, chatFilter, projectFilter, projectNameById, query, t, locale])

  const chatOptions = useMemo(
    () => [
      { value: '', label: t('settings.archivedAllChats') },
      { value: 'project', label: t('settings.archivedProjectChats') },
      { value: 'free', label: t('settings.archivedFreeChats') },
    ],
    [t, locale],
  )

  const projectOptions = useMemo(
    () => [
      { value: '', label: t('settings.archivedAllProjects') },
      ...projects.map((project) => ({
        value: project.id,
        label: project.name,
      })),
    ],
    [projects, t, locale],
  )

  const empty = groups.length === 0

  return (
    <div className={styles.page}>
      <div className={styles.inner}>
        <header className={styles.header}>
          <h1 className={styles.title}>{t('settings.archivedChats')}</h1>
          <p className={styles.subtitle}>{t('settings.archivedChatsHint')}</p>
        </header>

        <div className={styles.controls}>
          <SearchField
            value={query}
            onChange={setQuery}
            placeholder={t('settings.archivedSearch')}
            // 设置页入栈动画期间不抢焦点，否则会滚动容器、闪烁并越界。
            autoFocus={false}
            className={styles.search}
          />
          <div className={styles.select}>
            <SelectMenu
              value={chatFilter}
              options={chatOptions}
              onChange={setChatFilter}
              ariaLabel={t('settings.archivedAllChats')}
            />
          </div>
          <div className={styles.select}>
            <SelectMenu
              value={projectFilter}
              options={projectOptions}
              onChange={setProjectFilter}
              ariaLabel={t('settings.archivedAllProjects')}
            />
          </div>
        </div>

        {loading && items.length === 0 ? (
          <p className={styles.status}>{t('settings.archivedLoading')}</p>
        ) : empty ? (
          <div className={styles.empty}>
            <p className={styles.emptyTitle}>{t('settings.archivedEmpty')}</p>
            <p className={styles.emptyHint}>
              {t('settings.archivedEmptyHint')}
            </p>
          </div>
        ) : (
          <div className={styles.groups}>
            {groups.map((group) => (
              <section key={group.key} className={styles.group}>
                <div className={styles.groupHeader}>
                  <span className={styles.groupName}>
                    <FolderIcon size={13} className={styles.groupIcon} />
                    {group.name}
                  </span>
                  <span className={styles.groupCount}>
                    {tn('settings.archivedCount', group.items.length)}
                  </span>
                </div>
                <div className={styles.rows}>
                  {group.items.map((item) => (
                    <div key={item.id} className={styles.row}>
                      <div className={styles.rowMain}>
                        <span className={styles.rowTitle}>{item.title}</span>
                        {item.updatedAt ? (
                          <span className={styles.rowDate}>
                            {formatDayLabel(item.updatedAt)} ·{' '}
                            {formatClock(item.updatedAt)}
                          </span>
                        ) : null}
                      </div>
                      {onRestore || onDelete ? (
                        <div className={styles.actions}>
                          {onRestore ? (
                            <button
                              type="button"
                              className={styles.action}
                              onClick={() => onRestore(item.id)}
                            >
                              {t('settings.archivedRestore')}
                            </button>
                          ) : null}
                          {onDelete ? (
                            <button
                              type="button"
                              className={`${styles.action} ${styles.danger}`}
                              onClick={() => onDelete(item.id)}
                            >
                              {t('settings.archivedDelete')}
                            </button>
                          ) : null}
                        </div>
                      ) : null}
                    </div>
                  ))}
                </div>
              </section>
            ))}
          </div>
        )}
      </div>
    </div>
  )
}
