import { useRef, useState } from 'react'
import { useI18n } from '../../i18n'
import type { MessageKey } from '../../i18n/messages'
import { AVATAR_SHAPE_COUNT, Avatar } from '../Avatar/Avatar'
import { Button } from '../Button/Button'
import { SegmentedControl } from '../settings/SegmentedControl'
import styles from './NewBotAvatarPicker.module.css'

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

/** 透明底色：头像只保留眼睛/表情，不画色块。 */
export const TRANSPARENT_AVATAR_COLOR = 'transparent'

/** 选图上限；超过后拒绝，避免把大图写进 localStorage。 */
const IMAGE_MAX_BYTES = 4 * 1024 * 1024
/** 头像最长边；头像最大渲染 56px，128px 足够且只占几 KB。 */
const IMAGE_SIZE = 128

export type BotAvatarKind = 'eyes' | 'emoji' | 'image'

/** 新建机器人时随创建请求一起提交的头像外观。 */
export interface BotAvatarDraft {
  kind: BotAvatarKind
  emoji: string
  imageUrl?: string
  color: string
  shape: number
}

export interface NewBotAvatarPickerProps {
  value: BotAvatarDraft
  onChange: (next: BotAvatarDraft) => void
}

const AVATAR_KIND_OPTIONS: Array<{ value: BotAvatarKind; label: MessageKey }> = [
  { value: 'eyes', label: 'bot.avatarKindEyes' },
  { value: 'emoji', label: 'bot.avatarKindEmoji' },
  { value: 'image', label: 'bot.avatarKindImage' },
]

/** 页面打开时抽一次形状；创建后随头像保存，之后不再随 bot id 变化。 */
export function createBotAvatarDraft(): BotAvatarDraft {
  return {
    kind: 'eyes',
    emoji: AVATAR_EMOJIS[0],
    color: AVATAR_COLORS[0],
    shape: Math.floor(Math.random() * AVATAR_SHAPE_COUNT),
  }
}

function loadImage(url: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const image = new Image()
    image.onload = () => resolve(image)
    image.onerror = () => reject(new Error('image decode failed'))
    image.src = url
  })
}

/**
 * 读入图片并居中裁成正方形，输出 128px 的 webp data URL。
 *
 * 头像各处最大只渲染 56px；直接存原图会很快撑爆 localStorage，所以这里统一
 * 降采样。只接受 image/*，4MB 以上的文件在解码前就拒绝。
 */
async function readAvatarImage(file: File): Promise<string> {
  if (!file.type.startsWith('image/') || file.size > IMAGE_MAX_BYTES) {
    throw new Error('unsupported image')
  }
  const url = URL.createObjectURL(file)
  try {
    const image = await loadImage(url)
    const canvas = document.createElement('canvas')
    canvas.width = IMAGE_SIZE
    canvas.height = IMAGE_SIZE
    const context = canvas.getContext('2d')
    if (!context) throw new Error('canvas unavailable')
    const side = Math.min(image.width, image.height)
    context.drawImage(
      image,
      (image.width - side) / 2,
      (image.height - side) / 2,
      side,
      side,
      0,
      0,
      IMAGE_SIZE,
      IMAGE_SIZE,
    )
    return canvas.toDataURL('image/webp', 0.86)
  } finally {
    URL.revokeObjectURL(url)
  }
}

/**
 * 新建机器人页的头像编辑器：默认双眼（形状随机、颜色可选）、emoji 或图片。
 *
 * 只负责头像外观，不读取名称等身份字段；图片在读入时就地压缩，交给父组件
 * 的始终是可以直接放进 localStorage 的 data URL。
 */
export function NewBotAvatarPicker({
  value,
  onChange,
}: NewBotAvatarPickerProps) {
  const { t } = useI18n()
  const [error, setError] = useState<string | null>(null)
  const fileInput = useRef<HTMLInputElement>(null)

  const patch = (next: Partial<BotAvatarDraft>) => {
    onChange({ ...value, ...next })
  }

  const pickImage = async (file: File) => {
    try {
      const imageUrl = await readAvatarImage(file)
      setError(null)
      patch({ imageUrl })
    } catch {
      setError(t('bot.imageReadFailed'))
    }
  }

  return (
    <>
      <div className={styles.modeRow}>
        <span className={styles.groupLabel}>{t('bot.avatar')}</span>
        <SegmentedControl
          label={t('bot.avatarStyle')}
          value={value.kind}
          options={AVATAR_KIND_OPTIONS.map((option) => ({
            value: option.value,
            label: t(option.label),
          }))}
          onChange={(kind) => patch({ kind })}
        />
      </div>

      {value.kind === 'eyes' ? (
        <p className={styles.hint}>{t('bot.avatarHint')}</p>
      ) : value.kind === 'emoji' ? (
        <div className={styles.avatarRow}>
          {AVATAR_EMOJIS.map((item) => (
            <button
              key={item}
              type="button"
              className={styles.avatarOption}
              data-selected={item === value.emoji ? 'true' : undefined}
              aria-label={t('bot.selectEmoji', { emoji: item })}
              aria-pressed={item === value.emoji}
              onClick={() => patch({ emoji: item })}
            >
              <Avatar
                id={`new-bot-emoji-${item}`}
                name={item}
                emoji={item}
                color={value.color}
                size={36}
              />
            </button>
          ))}
        </div>
      ) : (
        <div className={styles.imageRow}>
          <Avatar
            id="new-bot-image"
            name={t('bot.avatarKindImage')}
            imageUrl={value.imageUrl}
            color={value.color}
            shape={value.shape}
            size={56}
          />
          <div className={styles.imageActions}>
            <div className={styles.imageButtons}>
              <Button
                tone="secondary"
                onClick={() => fileInput.current?.click()}
              >
                {t('bot.pickImage')}
              </Button>
              {value.imageUrl ? (
                <Button tone="plain" onClick={() => patch({ imageUrl: undefined })}>
                  {t('bot.removeImage')}
                </Button>
              ) : null}
            </div>
            <span className={styles.hint}>{t('bot.imageHint')}</span>
          </div>
          <input
            ref={fileInput}
            type="file"
            accept="image/*"
            className={styles.fileInput}
            onChange={(event) => {
              const file = event.target.files?.[0]
              // 清空 value：同一张图重新选择时也要触发 change。
              event.target.value = ''
              if (file) void pickImage(file)
            }}
          />
        </div>
      )}

      {value.kind !== 'image' ? (
        <div className={styles.colorRow}>
          <button
            type="button"
            className={`${styles.colorOption} ${styles.colorOptionTransparent}`}
            data-selected={
              value.color === TRANSPARENT_AVATAR_COLOR ? 'true' : undefined
            }
            aria-label={t('bot.selectTransparentColor')}
            aria-pressed={value.color === TRANSPARENT_AVATAR_COLOR}
            title={t('bot.transparentColor')}
            onClick={() => patch({ color: TRANSPARENT_AVATAR_COLOR })}
          />
          {AVATAR_COLORS.map((item) => (
            <button
              key={item}
              type="button"
              className={styles.colorOption}
              style={{ background: item }}
              data-selected={item === value.color ? 'true' : undefined}
              aria-label={t('bot.selectColor', { color: item })}
              aria-pressed={item === value.color}
              onClick={() => patch({ color: item })}
            />
          ))}
        </div>
      ) : null}

      {error ? <p className={styles.error}>{error}</p> : null}
    </>
  )
}
