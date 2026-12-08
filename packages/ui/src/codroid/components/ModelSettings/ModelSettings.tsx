import { useEffect, useRef, useState } from 'react'
import {
  ArrowUpIcon,
  CubeIcon,
  EyeIcon,
  EyeOffIcon,
  GripIcon,
  PlusIcon,
  RefreshIcon,
  TestIcon,
  TrashIcon,
  XIcon,
} from '../../icons'
import { useI18n } from '../../i18n'
import type {
  ModelApiView,
  ModelProviderView,
  ProviderDraftView,
  ProviderModelView,
} from '../../model'
import { Button } from '../Button/Button'
import { Input } from '../base'
import { ConfirmDialog } from '../ConfirmDialog/ConfirmDialog'
import { Modal } from '../Modal/Modal'
import { ModelDialog } from '../ModelDialog/ModelDialog'
import { SelectMenu } from '../SelectMenu/SelectMenu'
import { Switch } from '../Switch/Switch'
import { SettingsGroup } from '../settings/SettingsGroup'
import { SettingsPage } from '../settings/SettingsPage'
import styles from './ModelSettings.module.css'

/** 默认 / 快速模型下拉的一个选项；`value` 是 `provider/model`。 */
export interface ModelChoiceView {
  value: string
  label: string
}

export interface ModelSettingsProps {
  providers: ModelProviderView[]
  /** runtime 当前可用模型；空数组表示还没有配置任何模型。 */
  models: ModelChoiceView[]
  /** 当前默认模型；空字符串表示未设置。 */
  defaultModel: string
  /** 当前快速模型；空字符串表示跟随默认模型。 */
  fastModel: string
  defaultsBusy?: boolean
  onChangeDefaults: (next: { defaultModel: string; fastModel: string }) => void
  /** 当前正在编辑的供应商；选中即编辑，修改由上层自动保存。 */
  draft: ProviderDraftView | null
  error?: string | null
  saving?: boolean
  discovering?: boolean
  onSelectProvider: (provider: ModelProviderView) => void
  onChangeDraft: (draft: ProviderDraftView) => void
  onRefreshModels: (draft: ProviderDraftView) => void
  onTestModel: (
    draft: ProviderDraftView,
    modelId: string,
  ) => Promise<{ ok: boolean; error?: string }>
  onNotify: (text: string) => void
  onDelete: (id: string) => void | Promise<void>
  /** 打开预设挑选层。 */
  onOpenPresets: () => void
  presetsOpen: boolean
  presetItems: Array<{
    id: string
    name: string
    hint: string
    draft: ProviderDraftView
  }>
  onPickPreset: (item: {
    id: string
    name: string
    draft: ProviderDraftView
  }) => void
  onClosePresets: () => void
}

const API_OPTIONS: Array<{ value: ModelApiView; label: string }> = [
  { value: 'chat', label: 'Chat Completions' },
  { value: 'responses', label: 'Responses' },
  { value: 'anthropic', label: 'Anthropic Messages' },
]

/** 供应商列表与编辑表单：选中即编辑，改动自动保存。 */
export function ModelSettings({
  providers,
  models,
  defaultModel,
  fastModel,
  defaultsBusy = false,
  onChangeDefaults,
  draft,
  error,
  saving = false,
  discovering = false,
  onSelectProvider,
  onChangeDraft,
  onRefreshModels,
  onTestModel,
  onNotify,
  onDelete,
  onOpenPresets,
  presetsOpen,
  presetItems,
  onPickPreset,
  onClosePresets,
}: ModelSettingsProps) {
  const { t } = useI18n()
  const [revealKey, setRevealKey] = useState(false)
  const [deleteTarget, setDeleteTarget] = useState<{
    id: string
    name: string
  } | null>(null)
  const [modelDialog, setModelDialog] = useState<{
    index: number | null
    model: ProviderModelView | null
  } | null>(null)
  const [dragOver, setDragOver] = useState<number | null>(null)
  const [testing, setTesting] = useState<Record<string, boolean>>({})
  const [tested, setTested] = useState<Record<string, boolean>>({})
  const dragIndex = useRef<number | null>(null)

  const pendingNew = draft !== null && !draft.id
  const pendingProvider: ModelProviderView | null =
    pendingNew && draft
      ? {
          id: '__pending__',
          name: draft.name.trim() || t('models.newProvider'),
          api: draft.api,
          baseUrl: draft.baseUrl,
          apiKey: draft.apiKey ?? '',
          enabled: draft.enabled,
          models: draft.models,
        }
      : null
  const listed = pendingProvider ? [pendingProvider, ...providers] : providers
  const activeId = draft ? (draft.id ?? '__pending__') : null

  // 切换供应商时清掉上一家的测试结果。
  useEffect(() => {
    setTesting({})
    setTested({})
  }, [draft?.id])

  const configured = providers.some(
    (provider) =>
      provider.enabled && provider.models.some((model) => model.enabled),
  )
  const effectiveDefault = models.some((item) => item.value === defaultModel)
    ? defaultModel
    : (models[0]?.value ?? '')
  const effectiveFast = models.some((item) => item.value === fastModel)
    ? fastModel
    : ''

  const openAddModel = () => setModelDialog({ index: null, model: null })
  const openEditModel = (index: number, model: ProviderModelView) =>
    setModelDialog({ index, model })
  const closeModelDialog = () => setModelDialog(null)
  const saveModel = (model: ProviderModelView) => {
    if (!draft || !modelDialog) return
    const next =
      modelDialog.index === null
        ? [...draft.models, model]
        : draft.models.map((item, at) =>
            at === modelDialog.index ? model : item,
          )
    onChangeDraft({ ...draft, models: next })
    setModelDialog(null)
  }
  const removeModel = (index: number) => {
    if (!draft) return
    onChangeDraft({
      ...draft,
      models: draft.models.filter((_, at) => at !== index),
    })
  }
  const toggleModel = (index: number, enabled: boolean) => {
    if (!draft) return
    onChangeDraft({
      ...draft,
      models: draft.models.map((item, at) =>
        at === index ? { ...item, enabled } : item,
      ),
    })
  }
  const dropModel = (target: number) => {
    const from = dragIndex.current
    dragIndex.current = null
    setDragOver(null)
    if (from === null || from === target || !draft) return
    const next = [...draft.models]
    const [moved] = next.splice(from, 1)
    next.splice(target, 0, moved)
    onChangeDraft({ ...draft, models: next })
  }

  const testModel = async (model: ProviderModelView) => {
    if (!draft || testing[model.id]) return
    setTesting((current) => ({ ...current, [model.id]: true }))
    setTested((current) => ({ ...current, [model.id]: false }))
    try {
      const result = await onTestModel(draft, model.id)
      if (result.ok) {
        setTested((current) => ({ ...current, [model.id]: true }))
      } else {
        onNotify(result.error?.trim() || t('models.testFailed'))
      }
    } catch (cause) {
      onNotify(cause instanceof Error ? cause.message : String(cause))
    } finally {
      setTesting((current) => ({ ...current, [model.id]: false }))
    }
  }

  const canRefresh = Boolean(draft && ((draft.apiKey ?? '').trim() || draft.id))

  return (
    <>
      <SettingsPage
        title={t('models.title')}
        subtitle={t('models.subtitle')}
        actions={
          <Button tone="primary" onClick={onOpenPresets}>
            <PlusIcon size={13} />
            {t('models.addProvider')}
          </Button>
        }
      >
        <div className={styles.body}>
          <aside className={styles.side}>
            <p className={styles.sideLabel}>{t('models.customProviders')}</p>
            {listed.length === 0 ? (
              <p className={styles.sideEmpty}>{t('models.noProviders')}</p>
            ) : (
              listed.map((provider) => (
                <button
                  key={provider.id}
                  type="button"
                  className={styles.sideRow}
                  data-active={activeId === provider.id ? 'true' : undefined}
                  onClick={() => {
                    if (provider.id === '__pending__') return
                    onSelectProvider(provider)
                  }}
                >
                  <span
                    className={styles.sideDot}
                    data-on={provider.enabled ? 'true' : undefined}
                    aria-hidden="true"
                  />
                  <span className={styles.sideName}>{provider.name}</span>
                </button>
              ))
            )}
          </aside>

          <section className={styles.detail}>
            {draft ? (
              <>
                <header className={styles.detailHead}>
                  <CubeIcon size={16} />
                  <h2 className={styles.detailTitle}>
                    {draft.name.trim() || t('models.newProvider')}
                  </h2>
                  <Switch
                    checked={draft.enabled !== false}
                    label={t('models.enableProvider')}
                    onChange={(enabled) => onChangeDraft({ ...draft, enabled })}
                  />
                  {draft.id ? (
                    <button
                      type="button"
                      className={styles.deleteButton}
                      aria-label={t('models.deleteProvider')}
                      onClick={() =>
                        setDeleteTarget({
                          id: draft.id!,
                          name: draft.name.trim() || draft.id!,
                        })
                      }
                    >
                      <TrashIcon size={14} />
                    </button>
                  ) : null}
                </header>

                <div className={styles.form}>
                  <Field label={t('common.name')}>
                    <Input
                      className={styles.input}
                      size="sm"
                      value={draft.name}
                      placeholder={t('models.namePlaceholder')}
                      onValueChange={(name) => onChangeDraft({ ...draft, name })}
                    />
                  </Field>

                  <Field label={t('models.baseUrl')}>
                    <Input
                      className={styles.input}
                      size="sm"
                      value={draft.baseUrl}
                      placeholder="https://api.example.com/v1"
                      onValueChange={(baseUrl) =>
                        onChangeDraft({ ...draft, baseUrl })
                      }
                    />
                  </Field>

                  <Field label={t('models.apiFormat')}>
                    <SelectMenu
                      value={draft.api}
                      options={API_OPTIONS}
                      ariaLabel={t('models.apiFormat')}
                      block
                      onChange={(api) =>
                        onChangeDraft({
                          ...draft,
                          api: api as ModelApiView,
                        })
                      }
                    />
                  </Field>

                  <Field label={t('models.apiKey')}>
                    <div className={styles.keyField}>
                      <Input
                        className={`${styles.input} ${styles.keyInput}`}
                        size="sm"
                        type={revealKey ? 'text' : 'password'}
                        value={draft.apiKey ?? ''}
                        placeholder={t('models.apiKeyPlaceholder')}
                        onValueChange={(apiKey) =>
                          onChangeDraft({ ...draft, apiKey })
                        }
                      />
                      <button
                        type="button"
                        className={styles.keyEye}
                        aria-label={
                          revealKey
                            ? t('models.hideApiKey')
                            : t('models.showApiKey')
                        }
                        onClick={() => setRevealKey((value) => !value)}
                      >
                        {revealKey ? (
                          <EyeOffIcon size={15} />
                        ) : (
                          <EyeIcon size={15} />
                        )}
                      </button>
                    </div>
                  </Field>

                  <div className={styles.modelHead}>
                    <span className={styles.fieldLabel}>
                      {t('models.modelList')}
                    </span>
                    <div className={styles.modelActions}>
                      <button
                        type="button"
                        className={styles.refreshButton}
                        aria-label={t('models.refreshModels')}
                        title={
                          canRefresh
                            ? t('models.refreshModels')
                            : t('models.fillApiKeyFirst')
                        }
                        disabled={discovering || !canRefresh}
                        onClick={() => onRefreshModels(draft)}
                      >
                        <RefreshIcon
                          size={14}
                          className={discovering ? styles.spinning : undefined}
                        />
                      </button>
                      <Button tone="secondary" onClick={openAddModel}>
                        <PlusIcon size={12} />
                        {t('models.addModel')}
                      </Button>
                    </div>
                  </div>

                  {draft.models.length === 0 ? (
                    <p className={styles.hintBox}>{t('models.noModelsHint')}</p>
                  ) : (
                    <div className={styles.models}>
                      {draft.models.map((model, index) => (
                        // biome-ignore lint/a11y/noStaticElementInteractions: 拖拽排序行
                        <div
                          key={model.id}
                          className={styles.modelRow}
                          data-over={dragOver === index ? 'true' : undefined}
                          draggable
                          onDragStart={() => {
                            dragIndex.current = index
                          }}
                          onDragOver={(event) => {
                            event.preventDefault()
                            setDragOver(index)
                          }}
                          onDragLeave={() => setDragOver(null)}
                          onDrop={() => dropModel(index)}
                          onDragEnd={() => {
                            dragIndex.current = null
                            setDragOver(null)
                          }}
                        >
                          <span className={styles.grip} aria-hidden="true">
                            <GripIcon size={14} />
                          </span>
                          <span className={styles.modelInfo}>
                            <span className={styles.modelId}>{model.id}</span>
                            <ModelBadges model={model} />
                          </span>
                          <button
                            type="button"
                            className={styles.testButton}
                            data-ok={tested[model.id] ? 'true' : undefined}
                            aria-label={t('models.testModel', { id: model.id })}
                            title={
                              tested[model.id]
                                ? t('models.testHealthy')
                                : t('models.testConnectivity')
                            }
                            disabled={testing[model.id]}
                            onClick={() => void testModel(model)}
                          >
                            {testing[model.id] ? (
                              <RefreshIcon
                                size={13}
                                className={styles.spinning}
                              />
                            ) : (
                              <TestIcon size={13} />
                            )}
                          </button>
                          <Switch
                            checked={model.enabled}
                            label={t('models.enableModel', { id: model.id })}
                            onChange={(enabled) => toggleModel(index, enabled)}
                          />
                          <button
                            type="button"
                            className={styles.modelEdit}
                            onClick={() => openEditModel(index, model)}
                          >
                            {t('common.edit')}
                          </button>
                          <button
                            type="button"
                            className={styles.iconButton}
                            aria-label={t('models.removeModel', {
                              id: model.id,
                            })}
                            onClick={() => removeModel(index)}
                          >
                            <XIcon size={13} />
                          </button>
                        </div>
                      ))}
                    </div>
                  )}

                  {error ? <p className={styles.error}>{error}</p> : null}
                </div>
              </>
            ) : (
              <div className={styles.placeholder}>
                <CubeIcon size={22} />
                <p className={styles.placeholderTitle}>
                  {t('models.placeholderTitle')}
                </p>
                <p className={styles.placeholderHint}>
                  {t('models.placeholderHint')}
                </p>
                <div className={styles.placeholderActions}>
                  <Button tone="primary" onClick={onOpenPresets}>
                    <PlusIcon size={13} />
                    {t('models.addProvider')}
                  </Button>
                </div>
              </div>
            )}
          </section>
        </div>

        {configured && models.length > 0 ? (
          <SettingsGroup label={t('models.defaultGroup')}>
            <div className={styles.defaultsRow}>
              <span className={styles.defaultsLabel}>
                {t('models.defaultModel')}
              </span>
              <SelectMenu
                value={effectiveDefault}
                options={models}
                ariaLabel={t('models.defaultModel')}
                disabled={defaultsBusy}
                onChange={(value) =>
                  onChangeDefaults({
                    defaultModel: value,
                    fastModel: effectiveFast,
                  })
                }
              />
            </div>
            <div className={styles.defaultsRow}>
              <span className={styles.defaultsLabel}>
                {t('models.fastModel')}
              </span>
              <SelectMenu
                value={effectiveFast}
                options={[
                  { value: '', label: t('models.followDefault') },
                  ...models,
                ]}
                ariaLabel={t('models.fastModel')}
                disabled={defaultsBusy}
                onChange={(value) =>
                  onChangeDefaults({
                    defaultModel: effectiveDefault,
                    fastModel: value,
                  })
                }
              />
            </div>
          </SettingsGroup>
        ) : null}
      </SettingsPage>

      <Modal
        open={presetsOpen}
        title={t('models.addProvider')}
        width={720}
        onClose={onClosePresets}
      >
        <div className={styles.presetGrid}>
          {presetItems.map((item) => (
            <button
              key={item.id}
              type="button"
              className={styles.presetCard}
              onClick={() => onPickPreset(item)}
            >
              <span className={styles.presetIcon}>
                <CubeIcon size={18} />
              </span>
              <span className={styles.presetText}>
                <span className={styles.presetName}>{item.name}</span>
                <span className={styles.presetHint}>{item.hint}</span>
              </span>
              <ArrowUpIcon size={12} className={styles.presetArrow} />
            </button>
          ))}
          <button
            type="button"
            className={styles.presetCard}
            onClick={() =>
              onPickPreset({
                id: 'custom',
                name: t('models.customProviderName'),
                draft: emptyDraftLike(),
              })
            }
          >
            <span className={styles.presetIcon}>
              <PlusIcon size={18} />
            </span>
            <span className={styles.presetText}>
              <span className={styles.presetName}>
                {t('models.createCustomProvider')}
              </span>
              <span className={styles.presetHint}>
                {t('models.customProviderHint')}
              </span>
            </span>
          </button>
        </div>
      </Modal>

      <ModelDialog
        open={modelDialog !== null}
        model={modelDialog?.model ?? null}
        existingIds={draft?.models.map((model) => model.id) ?? []}
        onClose={closeModelDialog}
        onSave={saveModel}
      />

      <ConfirmDialog
        open={deleteTarget !== null}
        title={t('models.deleteProvider')}
        description={
          deleteTarget
            ? t('models.deleteProviderDescription', { name: deleteTarget.name })
            : undefined
        }
        confirmLabel={t('common.delete')}
        danger
        onClose={() => setDeleteTarget(null)}
        onConfirm={async () => {
          if (deleteTarget) {
            await onDelete(deleteTarget.id)
          }
        }}
      />
    </>
  )
}

/** 列表里的模型能力摘要：上下文 + 多模态输入。 */
function ModelBadges({ model }: { model: ProviderModelView }) {
  const { t } = useI18n()
  const multimodal = [
    model.supportsVision ? t('models.image') : null,
    model.supportsVideo ? t('models.video') : null,
    model.supportsPdf ? t('models.pdf') : null,
  ].filter((item): item is string => item !== null)
  return (
    <span className={styles.modelMetaLine}>
      <span className={styles.modelMeta}>
        {Math.round(model.contextWindow / 1000)}k
      </span>
      {multimodal.length > 0 ? (
        <span className={styles.badge}>{multimodal.join(' · ')}</span>
      ) : null}
    </span>
  )
}

function emptyDraftLike(): ProviderDraftView {
  return {
    name: '',
    api: 'chat',
    baseUrl: '',
    apiKey: '',
    enabled: true,
    models: [],
  }
}

function Field({
  label,
  children,
}: {
  label: string
  children: React.ReactNode
}) {
  return (
    <div className={styles.field}>
      <span className={styles.fieldLabel}>{label}</span>
      {children}
    </div>
  )
}
