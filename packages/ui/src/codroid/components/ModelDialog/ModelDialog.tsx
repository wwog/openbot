import { useEffect, useState } from 'react'
import {
  ChevronDownIcon,
  ChevronRightIcon,
  HelpIcon,
  LockIcon,
  PlusIcon,
  XIcon,
} from '../../icons'
import { useI18n } from '../../i18n'
import type { ProviderModelView } from '../../model'
import { Button } from '../Button/Button'
import { Checkbox, Input } from '../base'
import { Modal } from '../Modal/Modal'
import { Switch } from '../Switch/Switch'
import styles from './ModelDialog.module.css'

export interface ModelDialogProps {
  open: boolean
  /** 编辑时传入原模型；新增为 null。 */
  model: ProviderModelView | null
  /** 同一供应商下已存在的模型 id，用于重复校验（编辑时排除自身）。 */
  existingIds: string[]
  onClose: () => void
  onSave: (model: ProviderModelView) => void
}

const DEFAULT_CONTEXT = 128_000
const DEFAULT_MAX_OUTPUT = 8_192

/** 新增 / 编辑模型共用的模态；字段与列表展示一一对应。 */
export function ModelDialog({
  open,
  model,
  existingIds,
  onClose,
  onSave,
}: ModelDialogProps) {
  const { t } = useI18n()
  const [id, setId] = useState('')
  const [contextWindow, setContextWindow] = useState(String(DEFAULT_CONTEXT))
  const [maxOutputTokens, setMaxOutputTokens] = useState(
    String(DEFAULT_MAX_OUTPUT),
  )
  const [smartConfig, setSmartConfig] = useState(true)
  const [advancedOpen, setAdvancedOpen] = useState(false)
  const [supportsVision, setSupportsVision] = useState(false)
  const [supportsVideo, setSupportsVideo] = useState(false)
  const [supportsPdf, setSupportsPdf] = useState(false)
  const [structuredOutput, setStructuredOutput] = useState(false)
  const [webSearch, setWebSearch] = useState(false)
  const [systemMessages, setSystemMessages] = useState(false)
  const [reasoningLevels, setReasoningLevels] = useState<string[]>([])
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (!open) return
    setId(model?.id ?? '')
    setContextWindow(String(model?.contextWindow ?? DEFAULT_CONTEXT))
    setMaxOutputTokens(String(model?.maxOutputTokens ?? DEFAULT_MAX_OUTPUT))
    // 新模型默认交给智能配置填默认值；编辑已有模型时保留原值。
    setSmartConfig(model === null)
    setAdvancedOpen(false)
    setSupportsVision(model?.supportsVision ?? false)
    setSupportsVideo(model?.supportsVideo ?? false)
    setSupportsPdf(model?.supportsPdf ?? false)
    setStructuredOutput(model?.supportsStructuredOutput ?? false)
    setWebSearch(model?.supportsWebSearch ?? false)
    setSystemMessages(model?.supportsSystemMessages ?? false)
    setReasoningLevels(model?.reasoningLevels ?? [])
    setError(null)
  }, [open, model])

  const reset = () => {
    setId(model?.id ?? '')
    setContextWindow(String(DEFAULT_CONTEXT))
    setMaxOutputTokens(String(DEFAULT_MAX_OUTPUT))
    setSmartConfig(model === null)
    setSupportsVision(model?.supportsVision ?? false)
    setSupportsVideo(model?.supportsVideo ?? false)
    setSupportsPdf(model?.supportsPdf ?? false)
    setStructuredOutput(model?.supportsStructuredOutput ?? false)
    setWebSearch(model?.supportsWebSearch ?? false)
    setSystemMessages(model?.supportsSystemMessages ?? false)
    setReasoningLevels(model?.reasoningLevels ?? [])
    setError(null)
  }

  const save = () => {
    const trimmed = id.trim()
    if (!trimmed) {
      setError(t('models.modelIdRequired'))
      return
    }
    if (
      existingIds.some(
        (existing) => existing === trimmed && existing !== model?.id,
      )
    ) {
      setError(t('models.duplicateModelId'))
      return
    }
    const context = smartConfig ? DEFAULT_CONTEXT : Number(contextWindow)
    const maxOutput = smartConfig ? DEFAULT_MAX_OUTPUT : Number(maxOutputTokens)
    if (!Number.isFinite(context) || context <= 0) {
      setError(t('models.contextPositive'))
      return
    }
    if (!Number.isFinite(maxOutput) || maxOutput <= 0) {
      setError(t('models.maxOutputPositive'))
      return
    }
    const levels = reasoningLevels
      .map((level) => level.trim())
      .filter((level) => level.length > 0)
    onSave({
      id: trimmed,
      contextWindow: Math.round(context),
      maxOutputTokens: Math.round(maxOutput),
      supportsTools: model?.supportsTools ?? true,
      supportsReasoning:
        levels.length > 0 || (model?.supportsReasoning ?? false),
      supportsVision,
      supportsVideo,
      supportsPdf,
      supportsStructuredOutput: structuredOutput,
      supportsWebSearch: webSearch,
      supportsSystemMessages: systemMessages,
      reasoningLevels: levels,
      enabled: model?.enabled ?? true,
    })
  }

  return (
    <Modal
      open={open}
      title={model ? t('models.editModel') : t('models.addModel')}
      width={720}
      onClose={onClose}
      footer={
        <>
          <Button tone="plain" onClick={reset}>
            {t('models.resetForm')}
          </Button>
          <div className={styles.footerActions}>
            <Button tone="secondary" onClick={onClose}>
              {t('common.cancel')}
            </Button>
            <Button tone="primary" onClick={save}>
              {t('common.save')}
            </Button>
          </div>
        </>
      }
    >
      <div className={styles.smartRow}>
        <span className={styles.smartLabel}>
          {t('models.smartConfig')}
          <HelpIcon
            size={13}
            className={styles.help}
            aria-label={t('models.smartConfigHint')}
          />
        </span>
        <Switch
          checked={smartConfig}
          label={t('models.smartConfig')}
          onChange={setSmartConfig}
        />
      </div>

      <label className={styles.field}>
        <span className={styles.label}>{t('models.modelId')}</span>
        <Input
          className={styles.input}
          size="sm"
          value={id}
          placeholder={t('models.modelIdPlaceholder')}
          onValueChange={setId}
        />
      </label>

      <div className={styles.grid}>
        <label className={styles.field}>
          <span className={styles.label}>
            {t('models.contextWindow')}
            <HelpIcon size={13} className={styles.help} />
          </span>
          <Input
            className={styles.input}
            size="sm"
            inputMode="numeric"
            value={smartConfig ? '' : contextWindow}
            placeholder={String(DEFAULT_CONTEXT)}
            disabled={smartConfig}
            onValueChange={setContextWindow}
          />
        </label>
        <label className={styles.field}>
          <span className={styles.label}>
            {t('models.maxOutputTokens')}
            <HelpIcon size={13} className={styles.help} />
          </span>
          <Input
            className={styles.input}
            size="sm"
            inputMode="numeric"
            value={smartConfig ? '' : maxOutputTokens}
            placeholder={String(DEFAULT_MAX_OUTPUT)}
            disabled={smartConfig}
            onValueChange={setMaxOutputTokens}
          />
        </label>
      </div>

      <button
        type="button"
        className={styles.advancedToggle}
        onClick={() => setAdvancedOpen((current) => !current)}
      >
        {advancedOpen ? (
          <ChevronDownIcon size={14} />
        ) : (
          <ChevronRightIcon size={14} />
        )}
        {t('models.advanced')}
      </button>

      {advancedOpen ? (
        <div className={styles.advanced}>
          <section className={styles.group}>
            <span className={styles.label}>{t('models.inputTypes')}</span>
            <div className={styles.chips}>
              <CheckChip label={t('models.text')} checked locked />
              <CheckChip
                label={t('models.image')}
                checked={supportsVision}
                onChange={setSupportsVision}
              />
              <CheckChip
                label={t('models.video')}
                checked={supportsVideo}
                onChange={setSupportsVideo}
              />
              <CheckChip
                label={t('models.pdf')}
                checked={supportsPdf}
                onChange={setSupportsPdf}
              />
            </div>
          </section>

          <section className={styles.group}>
            <span className={styles.label}>{t('models.capabilities')}</span>
            <div className={styles.chips}>
              <CheckChip
                label={t('models.structuredOutput')}
                checked={structuredOutput}
                onChange={setStructuredOutput}
              />
              <CheckChip
                label={t('models.webSearch')}
                checked={webSearch}
                onChange={setWebSearch}
              />
              <CheckChip
                label={t('models.systemMessages')}
                checked={systemMessages}
                onChange={setSystemMessages}
              />
            </div>
          </section>

          <section className={styles.group}>
            <span className={styles.label}>{t('models.reasoningLevels')}</span>
            <div className={styles.levels}>
              {reasoningLevels.map((level, index) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: 并行输入框没有稳定 id
                <div className={styles.levelChip} key={index}>
                  <Input
                    className={styles.levelInput}
                    size="sm"
                    value={level}
                    placeholder={t('models.reasoningLevel', {
                      index: index + 1,
                    })}
                    onValueChange={(next) =>
                      setReasoningLevels((current) =>
                        current.map((item, at) => (at === index ? next : item)),
                      )
                    }
                  />
                  <button
                    type="button"
                    className={styles.levelRemove}
                    aria-label={t('models.removeReasoningLevel', {
                      index: index + 1,
                    })}
                    onClick={() =>
                      setReasoningLevels((current) =>
                        current.filter((_, at) => at !== index),
                      )
                    }
                  >
                    <XIcon size={11} />
                  </button>
                </div>
              ))}
              <button
                type="button"
                className={styles.levelAdd}
                aria-label={t('models.addReasoningLevel')}
                onClick={() =>
                  setReasoningLevels((current) => [...current, ''])
                }
              >
                <PlusIcon size={13} />
              </button>
            </div>
          </section>
        </div>
      ) : null}

      {error ? <p className={styles.error}>{error}</p> : null}
    </Modal>
  )
}

function CheckChip({
  label,
  checked,
  locked = false,
  onChange,
}: {
  label: string
  checked: boolean
  locked?: boolean
  onChange?: (checked: boolean) => void
}) {
  return (
    <label className={styles.chip} data-checked={checked ? 'true' : undefined}>
      <Checkbox
        checked={checked}
        disabled={locked}
        onCheckedChange={(next) => onChange?.(next)}
      />
      <span>{label}</span>
      {locked ? <LockIcon size={11} className={styles.lock} /> : null}
    </label>
  )
}
