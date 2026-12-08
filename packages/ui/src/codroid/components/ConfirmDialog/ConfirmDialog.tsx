import { useEffect, useState } from 'react'
import { t as translate, useI18n } from '../../i18n'
import { Button } from '../Button/Button'
import { Modal } from '../Modal/Modal'

export interface ConfirmDialogProps {
  open: boolean
  title: string
  description?: string
  confirmLabel?: string
  /** 危险操作：确认键默认红色、hover 黑色。 */
  danger?: boolean
  onClose: () => void
  onConfirm: () => Promise<unknown>
}

/**
 * 通用确认面板：删除机器人 / 供应商这类不可撤销的动作走它。
 *
 * 内容与按钮都交给统一的 `Modal` / `Button`，不再各自维护一套层叠与配色。
 */
export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel = translate('common.confirm'),
  danger = false,
  onClose,
  onConfirm,
}: ConfirmDialogProps) {
  const { t } = useI18n()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (open) {
      setBusy(false)
      setError(null)
    }
  }, [open])

  const submit = async () => {
    if (busy) return
    setBusy(true)
    setError(null)
    try {
      await onConfirm()
      onClose()
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
      setBusy(false)
    }
  }

  return (
    <Modal
      open={open}
      title={title}
      description={description}
      width={400}
      onClose={onClose}
      closeDisabled={busy}
      footer={
        <>
          <span />
          <div style={{ display: 'flex', gap: 8 }}>
            <Button tone="secondary" disabled={busy} onClick={onClose}>
              {t('common.cancel')}
            </Button>
            <Button
              tone={danger ? 'danger' : 'primary'}
              disabled={busy}
              onClick={() => void submit()}
            >
              {busy ? t('settings.processing') : confirmLabel}
            </Button>
          </div>
        </>
      }
    >
      {error ? (
        <p style={{ margin: 0, color: 'var(--danger)' }}>{error}</p>
      ) : null}
    </Modal>
  )
}
