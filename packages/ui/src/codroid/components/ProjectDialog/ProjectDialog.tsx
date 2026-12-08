import { useEffect, useState } from 'react'
import { useI18n } from '../../i18n'
import { XIcon } from '../../icons'
import styles from './ProjectDialog.module.css'

export interface ProjectDialogProps {
  open: boolean
  /** `rename` 改项目名；`delete` 从工作区移除项目。 */
  mode: 'rename' | 'delete'
  projectName: string
  onClose: () => void
  onRename?: (name: string) => Promise<unknown>
  onDelete?: () => Promise<unknown>
}

/**
 * 项目级管理动作的确认面板。
 *
 * 重命名与移除可从侧栏右键菜单或项目主页触发，这里只负责收尾的表单 / 确认弹层。
 */
export function ProjectDialog({
  open,
  mode,
  projectName,
  onClose,
  onRename,
  onDelete,
}: ProjectDialogProps) {
  const { t } = useI18n()
  const [name, setName] = useState(projectName)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  // 每次打开都从当前名字开始，并把上一次的错误 / 忙碌状态清掉。
  useEffect(() => {
    if (open) {
      setName(projectName)
      setBusy(false)
      setError(null)
    }
  }, [open, projectName])

  useEffect(() => {
    if (!open) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !busy) onClose()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [open, busy, onClose])

  if (!open) return null

  const renaming = mode === 'rename'
  const submit = async () => {
    if (busy) return
    const trimmed = name.trim()
    if (renaming && (!trimmed || trimmed === projectName)) {
      onClose()
      return
    }
    setBusy(true)
    setError(null)
    try {
      if (renaming) {
        await onRename?.(trimmed)
      } else {
        await onDelete?.()
      }
      onClose()
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
      setBusy(false)
    }
  }

  return (
    <div
      className={styles.layer}
      role="dialog"
      aria-modal="true"
      aria-label={
        renaming ? t('project.renameProject') : t('project.removeProject')
      }
    >
      <div
        className={styles.backdrop}
        onClick={busy ? undefined : onClose}
        aria-hidden="true"
      />
      <section className={styles.sheet}>
        <header className={styles.header}>
          <div className={styles.headText}>
            <h2 className={styles.title}>
              {renaming
                ? t('project.renameProject')
                : t('project.removeProject')}
            </h2>
            <p className={styles.subtitle}>
              {renaming
                ? t('project.renameDescription')
                : t('project.deleteDescription', { name: projectName })}
            </p>
          </div>
          <button
            type="button"
            className={styles.close}
            aria-label={t('common.close')}
            disabled={busy}
            onClick={onClose}
          >
            <XIcon size={13} />
          </button>
        </header>

        <div className={styles.body}>
          {renaming ? (
            <label className={styles.field}>
              <span className={styles.label}>{t('common.name')}</span>
              <input
                className={styles.input}
                value={name}
                autoFocus
                onChange={(event) => setName(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === 'Enter') void submit()
                }}
              />
            </label>
          ) : null}
          {error ? <p className={styles.error}>{error}</p> : null}
        </div>

        <footer className={styles.footer}>
          <button
            type="button"
            className={styles.secondary}
            disabled={busy}
            onClick={onClose}
          >
            {t('common.cancel')}
          </button>
          <button
            type="button"
            className={styles.primary}
            data-tone={renaming ? undefined : 'danger'}
            disabled={busy || (renaming && !name.trim())}
            onClick={() => void submit()}
          >
            {busy
              ? t('project.processing')
              : renaming
                ? t('common.save')
                : t('common.remove')}
          </button>
        </footer>
      </section>
    </div>
  )
}
