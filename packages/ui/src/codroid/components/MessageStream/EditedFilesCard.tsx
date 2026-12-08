// 变更卡：文件级增删统计 + 撤销/查看变更（glissé 按钮）+ 按需 diff。
// 文件超过 3 行默认折叠；点击文件行可看行级差异。

import { useState } from 'react'
import { ChevronDownIcon, DiffIcon, UndoIcon } from '../../icons'
import { t } from '../../i18n'
import { IosButton } from './ios-controls'
import { DiffPreview } from './DiffPreview'
import type { StreamDiffFile } from './stream-types'

interface EditedFilesCardProps {
  files: StreamDiffFile[]
  /** 已出现的文件数；缺省为全部。 */
  revealed?: number
  note?: string
  onUndo?: () => void
}

const COLLAPSE_AFTER = 3

export function EditedFilesCard({
  files,
  revealed,
  note,
  onUndo,
}: EditedFilesCardProps) {
  const [showAll, setShowAll] = useState(false)
  const [showDiffs, setShowDiffs] = useState(false)
  const [openDiffs, setOpenDiffs] = useState<Record<string, boolean>>({})
  const [undone, setUndone] = useState(false)

  const totalAdd = files.reduce((sum, file) => sum + file.additions, 0)
  const totalDel = files.reduce((sum, file) => sum + file.deletions, 0)
  const revealedCount = revealed ?? files.length
  const base = showAll ? files : files.slice(0, COLLAPSE_AFTER)
  const visible = base.slice(0, Math.max(0, Math.min(revealedCount, base.length)))
  const hasDiffs = files.some((file) => file.diff && file.diff.length > 0)

  const toggleDiff = (path: string) => {
    setOpenDiffs((value) => ({ ...value, [path]: !(value[path] ?? showDiffs) }))
  }

  if (files.length === 0) {
    return null
  }

  return (
    <div className="cx-stream cx-files" data-undone={undone}>
      <div className="cx-files__head">
        <div className="cx-files__tile" aria-hidden="true">
          <DiffIcon size={18} strokeWidth={1.7} />
        </div>
        <div className="cx-files__meta">
          <div className="cx-files__title">
            {undone
              ? t('session.streamUndone')
              : t('session.streamEditedCount', { count: files.length })}
          </div>
          <div className="cx-files__stats">
            <span className="cx-files__add">+{totalAdd}</span>
            <span className="cx-files__del">-{totalDel}</span>
          </div>
        </div>
        <div className="cx-files__actions">
          {onUndo && (
            <IosButton
              variant="glass"
              icon={<UndoIcon size={14} strokeWidth={1.8} />}
              disabled={undone}
              onClick={() => {
                setUndone(true)
                onUndo()
              }}
            >
              {t('session.streamUndo')}
            </IosButton>
          )}
          <IosButton
            variant="glass"
            disabled={!hasDiffs}
            onClick={() => {
              setShowDiffs((value) => !value)
              setOpenDiffs({})
            }}
          >
            {showDiffs
              ? t('session.streamHideDiff')
              : t('session.streamShowDiff')}
          </IosButton>
        </div>
      </div>

      <div className="cx-files__list">
        {visible.map((file) => {
          const expanded = openDiffs[file.path] ?? showDiffs
          const canExpand = Boolean(file.diff?.length)
          return (
            <div className="cx-files__entry" key={file.path}>
              <button
                className="cx-files__row"
                type="button"
                onClick={() => canExpand && toggleDiff(file.path)}
                aria-expanded={canExpand ? expanded : undefined}
              >
                <span className="cx-files__path">{file.path}</span>
                <span className="cx-files__rowstats">
                  <span className="cx-files__add">+{file.additions}</span>
                  <span className="cx-files__del">-{file.deletions}</span>
                </span>
                {canExpand && (
                  <ChevronDownIcon
                    size={14}
                    className="cx-files__chevron"
                    data-open={expanded}
                  />
                )}
              </button>
              {expanded && file.diff && (
                <div className="cx-files__diff">
                  <DiffPreview file={file} />
                </div>
              )}
            </div>
          )
        })}
      </div>

      {files.length > COLLAPSE_AFTER && revealedCount >= files.length && (
        <button
          className="cx-files__more"
          type="button"
          onClick={() => setShowAll((value) => !value)}
        >
          {showAll
            ? t('session.streamCollapseFiles')
            : t('session.streamShowMoreFiles', {
                count: files.length - COLLAPSE_AFTER,
              })}
          <ChevronDownIcon size={14} data-open={showAll} />
        </button>
      )}

      {note && <div className="cx-files__note">{note}</div>}
    </div>
  )
}
import './edited-files.css'
import './diff-preview.css'
