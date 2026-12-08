import { useState } from 'react'
import { useI18n } from '../../i18n'
import type { MessageKey } from '../../i18n/messages'
import type { AvatarEyeStyle } from '../../model'
import { AVATAR_SHAPE_COUNT, Avatar } from '../Avatar/Avatar'
import { Button } from '../Button/Button'
import { SegmentedControl } from '../settings/SegmentedControl'
import { TextField } from '../TextField/TextField'
import styles from './NewBotView.module.css'

/** 机器人可选的头像表情。 */
const AVATAR_EMOJIS = [
  '🦊',
  '🐼',
  '🦉',
  '🐙',
  '🤖',
  '🧠',
  '🌱',
  '🛠️',
  '✨',
  '🔭',
  '🎨',
  '📚',
  '🐱',
  '🐶',
  '🐰',
  '🦄',
  '🐝',
  '🦋',
  '🐢',
  '🐳',
  '🌟',
  '⚡',
  '🧩',
  '🎯',
  '🧪',
  '🛰️',
  '📦',
  '🗺️',
  '🌙',
  '🔥',
]

/** 头像底色；与主题无关，取自设计系统里饱和度偏低的一组。 */
const AVATAR_COLORS = [
  '#c98a6b',
  '#7c9cf5',
  '#6fb08b',
  '#c78bd6',
  '#d9b25f',
  '#6aa9c9',
]

/** 透明底色：头像只保留 emoji，不画色块。 */
export const TRANSPARENT_AVATAR_COLOR = 'transparent'

export type BotAvatarKind = 'eyes' | 'emoji'
export type BotModelRefView = 'default' | 'fast'
export type BotToolLevel = 'all' | 'read_only' | 'chat'

/** 形状索引；固定常量，避免用 map 下标当 key。 */
const AVATAR_SHAPES = Array.from(
  { length: AVATAR_SHAPE_COUNT },
  (_, index) => index,
)

export interface NewBotDraft {
  name: string
  role?: string
  instructions?: string
  /** 头像模式：眼睛系列选形状/色彩/眼睛，emoji 系列选表情。 */
  avatarKind: BotAvatarKind
  emoji?: string
  color?: string
  shape?: number
  eye?: AvatarEyeStyle
  /** 只挑引用：默认模型 / 快速模型，不直接挑具体供应商模型。 */
  modelRef: BotModelRefView
  toolLevel: BotToolLevel
}

/** 模型引用的解析结果，由渲染层注入；未配置时对应字段为 undefined。 */
export interface NewBotModelRefs {
  default?: string
  fast?: string
}

export interface NewBotViewProps {
  modelRefs: NewBotModelRefs
  onCreate: (draft: NewBotDraft) => Promise<unknown>
  onCancel: () => void
  className?: string
}

const AVATAR_KIND_OPTIONS: Array<{ value: BotAvatarKind; label: MessageKey }> = [
  { value: 'eyes', label: 'bot.avatarKindEyes' },
  { value: 'emoji', label: 'bot.avatarKindEmoji' },
]

const EYE_OPTIONS: Array<{ value: AvatarEyeStyle; label: MessageKey }> = [
  { value: 'single', label: 'bot.eyeSingle' },
  { value: 'double', label: 'bot.eyeDouble' },
  { value: 'round', label: 'bot.eyeRound' },
  { value: 'squint', label: 'bot.eyeSquint' },
]

const TOOL_LEVEL_OPTIONS: Array<{ value: BotToolLevel; label: MessageKey }> = [
  { value: 'all', label: 'bot.toolLevelAll' },
  { value: 'read_only', label: 'bot.toolLevelReadOnly' },
  { value: 'chat', label: 'bot.toolLevelChat' },
]

const TOOL_LEVEL_HINTS: Record<BotToolLevel, MessageKey> = {
  all: 'bot.toolLevelAllHint',
  read_only: 'bot.toolLevelReadOnlyHint',
  chat: 'bot.toolLevelChatHint',
}

const MODEL_REF_OPTIONS: Array<{ value: BotModelRefView; label: MessageKey }> = [
  { value: 'default', label: 'common.default' },
  { value: 'fast', label: 'bot.modelFast' },
]

/**
 * 新建机器人页：身份、头像、模型引用与工具级。
 *
 * 它是路由栈里的一页，而不是弹窗：创建过程需要选择头像、确认设定，后面还会
 * 继续加配置项，弹窗装不下。模型只选引用（默认 / 快速），具体模型由设置页的
 * 默认选择解析，避免在这里复制一份供应商目录。
 */
export function NewBotView({
  modelRefs,
  onCreate,
  onCancel,
  className,
}: NewBotViewProps) {
  const { t } = useI18n()
  const [name, setName] = useState('')
  const [role, setRole] = useState('')
  const [instructions, setInstructions] = useState('')
  const [avatarKind, setAvatarKind] = useState<BotAvatarKind>('eyes')
  const [emoji, setEmoji] = useState(AVATAR_EMOJIS[0])
  const [color, setColor] = useState(AVATAR_COLORS[0])
  const [shape, setShape] = useState(0)
  const [eye, setEye] = useState<AvatarEyeStyle>('single')
  const [modelRef, setModelRef] = useState<BotModelRefView>('default')
  const [toolLevel, setToolLevel] = useState<BotToolLevel>('all')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const fastAvailable = Boolean(modelRefs.fast)
  const selectedModel = modelRef === 'fast' ? modelRefs.fast : modelRefs.default
  const canSubmit = name.trim().length > 0 && !busy
  // 透明底色下形状/眼睛预览需要一块中性衬底，否则只剩几个点，选不出形状。
  const previewColor = color === TRANSPARENT_AVATAR_COLOR ? '#b8b2aa' : color
  const avatarKindOptions = AVATAR_KIND_OPTIONS.map((option) => ({
    value: option.value,
    label: t(option.label),
  }))
  const eyeOptions = EYE_OPTIONS.map((option) => ({
    value: option.value,
    label: t(option.label),
  }))
  const toolLevelOptions = TOOL_LEVEL_OPTIONS.map((option) => ({
    value: option.value,
    label: t(option.label),
  }))
  const modelRefOptions = MODEL_REF_OPTIONS.map((option) => ({
    value: option.value,
    label: t(option.label),
  }))

  const submit = async () => {
    const trimmed = name.trim()
    if (!trimmed || busy) {
      return
    }
    setBusy(true)
    setError(null)
    try {
      await onCreate({
        name: trimmed,
        role: role.trim() || undefined,
        instructions: instructions.trim() || undefined,
        avatarKind,
        emoji: avatarKind === 'emoji' ? emoji : undefined,
        color,
        shape: avatarKind === 'eyes' ? shape : undefined,
        eye: avatarKind === 'eyes' ? eye : undefined,
        modelRef,
        toolLevel,
      })
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
      setBusy(false)
    }
  }

  return (
    <div className={[styles.view, className ?? ''].filter(Boolean).join(' ')}>
      <div className={styles.stage}>
        <header className={styles.hero}>
          <Avatar
            id="new-bot-preview"
            name={name || t('bot.newBot')}
            emoji={avatarKind === 'emoji' ? emoji : undefined}
            shape={avatarKind === 'eyes' ? shape : undefined}
            eye={avatarKind === 'eyes' ? eye : undefined}
            color={color}
            size={56}
          />
          <div className={styles.heroText}>
            <h1 className={styles.title}>{t('bot.newBot')}</h1>
            <p className={styles.subtitle}>{t('bot.newBotSubtitle')}</p>
          </div>
        </header>

        <section className={styles.section}>
          <div className={styles.modeRow}>
            <span className={styles.groupLabel}>{t('bot.avatar')}</span>
            <SegmentedControl
              label={t('bot.avatarStyle')}
              value={avatarKind}
              options={avatarKindOptions}
              onChange={setAvatarKind}
            />
          </div>

          {avatarKind === 'eyes' ? (
            <>
              <div className={styles.shapeRow}>
                {AVATAR_SHAPES.map((shapeIndex) => (
                  <button
                    key={shapeIndex}
                    type="button"
                    className={styles.shapeOption}
                    data-selected={shapeIndex === shape ? 'true' : undefined}
                    aria-label={t('bot.shapeOption', { index: shapeIndex + 1 })}
                    aria-pressed={shapeIndex === shape}
                    onClick={() => setShape(shapeIndex)}
                  >
                    <Avatar
                      id={`new-bot-shape-${shapeIndex}`}
                      name={t('bot.shapeName', { index: shapeIndex + 1 })}
                      shape={shapeIndex}
                      eye={eye}
                      color={previewColor}
                      size={32}
                    />
                  </button>
                ))}
              </div>
              <div className={styles.eyeRow}>
                {eyeOptions.map((option) => (
                  <button
                    key={option.value}
                    type="button"
                    className={styles.eyeOption}
                    data-selected={option.value === eye ? 'true' : undefined}
                    aria-pressed={option.value === eye}
                    onClick={() => setEye(option.value)}
                  >
                    <Avatar
                      id={`new-bot-eye-${option.value}`}
                      name={option.label}
                      shape={shape}
                      eye={option.value}
                      color={previewColor}
                      size={24}
                    />
                    <span>{option.label}</span>
                  </button>
                ))}
              </div>
            </>
          ) : (
            <div className={styles.avatarRow}>
              {AVATAR_EMOJIS.map((item) => (
                <button
                  key={item}
                  type="button"
                  className={styles.avatarOption}
                  data-selected={item === emoji ? 'true' : undefined}
                  aria-label={t('bot.selectEmoji', { emoji: item })}
                  aria-pressed={item === emoji}
                  onClick={() => setEmoji(item)}
                >
                  <Avatar
                    id={`new-bot-emoji-${item}`}
                    name={item}
                    emoji={item}
                    color={color}
                    size={36}
                  />
                </button>
              ))}
            </div>
          )}

          <div className={styles.colorRow}>
            <button
              type="button"
              className={`${styles.colorOption} ${styles.colorOptionTransparent}`}
              data-selected={
                color === TRANSPARENT_AVATAR_COLOR ? 'true' : undefined
              }
              aria-label={t('bot.selectTransparentColor')}
              aria-pressed={color === TRANSPARENT_AVATAR_COLOR}
              title={t('bot.transparentColor')}
              onClick={() => setColor(TRANSPARENT_AVATAR_COLOR)}
            />
            {AVATAR_COLORS.map((item) => (
              <button
                key={item}
                type="button"
                className={styles.colorOption}
                style={{ background: item }}
                data-selected={item === color ? 'true' : undefined}
                aria-label={t('bot.selectColor', { color: item })}
                aria-pressed={item === color}
                onClick={() => setColor(item)}
              />
            ))}
          </div>
        </section>

        <section className={styles.section}>
          <TextField
            label={t('common.name')}
            value={name}
            onChange={setName}
            placeholder={t('bot.nameExample')}
            autoFocus
            // 新建机器人是推入路由：等入栈动画结束再聚焦，避免页面滚动越界。
            autoFocusDelay={420}
            maxLength={80}
            onKeyDown={(event) => {
              if (event.key === 'Enter') void submit()
            }}
          />
          <TextField
            label={t('bot.role')}
            value={role}
            onChange={setRole}
            placeholder={t('bot.roleExample')}
            maxLength={80}
          />
          <TextField
            label={t('bot.instructions')}
            value={instructions}
            onChange={setInstructions}
            placeholder={t('bot.instructionsPlaceholder')}
            multiline
            rows={5}
          />
        </section>

        <section className={styles.section}>
          <div className={styles.row}>
            <div className={styles.rowText}>
              <span className={styles.rowLabel}>{t('bot.modelRef')}</span>
              <span className={styles.rowHint}>
                {selectedModel
                  ? t('bot.modelRefHint', {
                      kind:
                        modelRef === 'fast'
                          ? t('bot.modelFast')
                          : t('common.default'),
                      model: selectedModel,
                    })
                  : t('bot.modelRefMissing')}
              </span>
            </div>
            <SegmentedControl
              label={t('bot.modelRef')}
              value={modelRef}
              options={modelRefOptions}
              disabledValues={fastAvailable ? [] : ['fast']}
              onChange={setModelRef}
            />
          </div>

          <div className={styles.row}>
            <div className={styles.rowText}>
              <span className={styles.rowLabel}>{t('bot.toolLevel')}</span>
              <span className={styles.rowHint}>
                {t(TOOL_LEVEL_HINTS[toolLevel])}
              </span>
            </div>
            <SegmentedControl
              label={t('bot.toolLevel')}
              value={toolLevel}
              options={toolLevelOptions}
              onChange={setToolLevel}
            />
          </div>
        </section>

        {error ? <p className={styles.error}>{error}</p> : null}
      </div>

      <footer className={styles.footer}>
        <Button tone="secondary" onClick={onCancel} disabled={busy}>
          {t('common.cancel')}
        </Button>
        <Button
          tone="primary"
          onClick={() => void submit()}
          disabled={!canSubmit}
        >
          {busy ? t('bot.creating') : t('bot.createBot')}
        </Button>
      </footer>
    </div>
  )
}
