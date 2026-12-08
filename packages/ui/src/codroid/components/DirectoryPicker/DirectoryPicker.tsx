import { useEffect, useState } from 'react'
import { ChevronLeftIcon, FolderIcon } from '../../icons'
import { useI18n } from '../../i18n'
import { Button } from '../Button/Button'
import { Modal } from '../Modal/Modal'
import styles from './DirectoryPicker.module.css'

export interface DirectoryListing {
  path: string
  parent?: string | null
  entries: string[]
}

export interface DirectoryPickerProps {
  open: boolean
  title?: string
  /** 读取一个目录；`undefined` 表示从宿主默认位置（home）开始。 */
  onList: (path?: string) => Promise<DirectoryListing>
  /** 用户确认了某个目录。 */
  onSelect: (path: string) => void
  onClose: () => void
}

/**
 * Web / 移动端的工作区选择器。
 *
 * 桌面壳用原生对话框（Electron `dialog.showOpenDialog`），浏览器里没有这个
 * API，所以由 bi 暴露 `fs/list`，这里只负责浏览与确认。两端的产物相同：
 * 一个绝对路径。
 */
export function DirectoryPicker({
  open,
  title,
  onList,
  onSelect,
  onClose,
}: DirectoryPickerProps) {
  const { t } = useI18n()
  const [listing, setListing] = useState<DirectoryListing | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [loading, setLoading] = useState(false)

  const load = async (path?: string) => {
    setLoading(true)
    setError(null)
    try {
      setListing(await onList(path))
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    } finally {
      setLoading(false)
    }
  }

  useEffect(() => {
    if (open) {
      setListing(null)
      void load()
    }
  }, [open])

  if (!open) {
    return null
  }

  return (
    <Modal
      open={open}
      title={title ?? t('data.selectProjectDirectory')}
      onClose={onClose}
      width={520}
      footer={
        <>
          <Button tone="plain" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button
            tone="primary"
            disabled={!listing || loading}
            onClick={() => listing && onSelect(listing.path)}
          >
            {t('common.confirm')}
          </Button>
        </>
      }
    >
      <div className={styles.wrapper}>
        <div className={styles.toolbar}>
          <button
            type="button"
            className={styles.up}
            disabled={!listing?.parent || loading}
            onClick={() => load(listing?.parent ?? undefined)}
            aria-label={t('common.back')}
          >
            <ChevronLeftIcon size={16} />
          </button>
          <span className={styles.path} title={listing?.path}>
            {listing?.path ?? '…'}
          </span>
        </div>

        {error ? <p className={styles.error}>{error}</p> : null}

        <div className={styles.list} role="listbox" aria-label={t('data.selectProjectDirectory')}>
          {loading && !listing ? (
            <p className={styles.hint}>{t('common.loading')}</p>
          ) : null}
          {listing?.entries.map((entry) => {
            const child = joinPath(listing.path, entry)
            return (
              <button
                key={entry}
                type="button"
                role="option"
                aria-selected={false}
                className={styles.row}
                onClick={() => load(child)}
              >
                <FolderIcon size={16} />
                <span className={styles.name}>{entry}</span>
              </button>
            )
          })}
          {listing && listing.entries.length === 0 && !loading ? (
            <p className={styles.hint}>{t('data.noSubdirectories')}</p>
          ) : null}
        </div>
      </div>
    </Modal>
  )
}

function joinPath(base: string, entry: string): string {
  if (base.endsWith('/') || base.endsWith('\\')) {
    return `${base}${entry}`
  }
  return `${base}/${entry}`
}
