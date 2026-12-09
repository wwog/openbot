import { useState } from 'react'
import { useI18n } from '../../i18n'
import type { MessageKey } from '../../i18n/messages'
import { Avatar } from '../Avatar/Avatar'
import { Button } from '../Button/Button'
import { SegmentedControl } from '../settings/SegmentedControl'
import { TextField } from '../TextField/TextField'
import {
  createBotAvatarDraft,
  NewBotAvatarPicker,
  type BotAvatarDraft,
} from './NewBotAvatarPicker'
import styles from './NewBotView.module.css'

export type BotVisibilityView = 'public' | 'scope' | 'private'

export interface NewBotDraft extends BotAvatarDraft {
  name: string
  /** 发现卡描述；服务端要求 1–200 字。 */
  description: string
  /** soul：这个机器人自己的私有提示资产。 */
  soul: string
  tags: string[]
  level: number
  visibility: BotVisibilityView
  scope: string
  /** 留空时使用服务端默认工作目录。 */
  workspace?: string
  plugins: string[]
}

export interface NewBotViewProps {
  onCreate: (draft: NewBotDraft) => Promise<unknown>
  onCancel: () => void
  className?: string
}

const VISIBILITY_OPTIONS: Array<{
  value: BotVisibilityView
  label: MessageKey
}> = [
  { value: 'public', label: 'bot.visibilityPublic' },
  { value: 'scope', label: 'bot.visibilityScope' },
  { value: 'private', label: 'bot.visibilityPrivate' },
]

const VISIBILITY_HINTS: Record<BotVisibilityView, MessageKey> = {
  public: 'bot.visibilityPublicHint',
  scope: 'bot.visibilityScopeHint',
  private: 'bot.visibilityPrivateHint',
}

/** 把逗号/换行分隔的输入折成去重列表；空项直接丢弃。 */
function splitList(value: string): string[] {
  return [
    ...new Set(
      value
        .split(/[,，\n]/)
        .map((item) => item.trim())
        .filter(Boolean),
    ),
  ]
}

/**
 * 新建机器人页：身份、头像、层级/可见性与会话模板。
 *
 * 它是路由栈里的一页，而不是弹窗：创建过程需要选择头像、确认设定，后面还会
 * 继续加配置项，弹窗装不下。字段与服务端 `POST /api/bots` 一一对应；模型与
 * 工具由 Agent 提供，不在这里重复挑。头像编辑器在 NewBotAvatarPicker。
 */
export function NewBotView({
  onCreate,
  onCancel,
  className,
}: NewBotViewProps) {
  const { t } = useI18n()
  const [name, setName] = useState('')
  const [description, setDescription] = useState('')
  const [soul, setSoul] = useState('')
  const [tags, setTags] = useState('')
  const [level, setLevel] = useState('0')
  const [visibility, setVisibility] = useState<BotVisibilityView>('public')
  const [scope, setScope] = useState('default')
  const [workspace, setWorkspace] = useState('')
  const [plugins, setPlugins] = useState('')
  const [avatar, setAvatar] = useState(createBotAvatarDraft)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const tagList = splitList(tags)
  const pluginList = splitList(plugins)
  const levelValue = Number(level)
  const levelValid =
    level.trim() !== '' && Number.isInteger(levelValue) && levelValue >= 0
  const scopeValue = scope.trim()
  const scopeValid = /^[A-Za-z0-9_-]{1,64}$/.test(scopeValue)
  const avatarReady = avatar.kind !== 'image' || Boolean(avatar.imageUrl)
  const canSubmit =
    name.trim().length > 0 &&
    description.trim().length > 0 &&
    soul.trim().length > 0 &&
    levelValid &&
    scopeValid &&
    avatarReady &&
    !busy
  const visibilityOptions = VISIBILITY_OPTIONS.map((option) => ({
    value: option.value,
    label: t(option.label),
  }))

  const submit = async () => {
    if (!canSubmit) return
    setBusy(true)
    setError(null)
    try {
      await onCreate({
        name: name.trim(),
        description: description.trim(),
        soul: soul.trim(),
        tags: tagList,
        level: levelValue,
        visibility,
        scope: scopeValue,
        ...(workspace.trim() ? { workspace: workspace.trim() } : {}),
        plugins: pluginList,
        kind: avatar.kind,
        emoji: avatar.emoji,
        imageUrl: avatar.imageUrl,
        color: avatar.color,
        shape: avatar.shape,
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
            name={name || t('bot.untitledBot')}
            imageUrl={avatar.kind === 'image' ? avatar.imageUrl : undefined}
            emoji={avatar.kind === 'emoji' ? avatar.emoji : undefined}
            color={avatar.color}
            shape={avatar.shape}
            size={56}
          />
          <div className={styles.heroText}>
            <h1 className={styles.title}>
              {name.trim() || t('bot.untitledBot')}
            </h1>
            <p className={styles.subtitle}>{t('bot.newBotSubtitle')}</p>
          </div>
        </header>

        <section className={styles.section}>
          <p className={styles.groupLabel}>{t('bot.identitySection')}</p>
          <TextField
            label={t('common.name')}
            value={name}
            onChange={setName}
            placeholder={t('bot.nameExample')}
            autoFocus
            // 新建机器人是推入路由：等入栈动画结束再聚焦，避免页面滚动越界。
            autoFocusDelay={420}
            maxLength={120}
            onKeyDown={(event) => {
              if (event.key === 'Enter') void submit()
            }}
          />
          <TextField
            label={t('bot.description')}
            value={description}
            onChange={setDescription}
            placeholder={t('bot.descriptionPlaceholder')}
            hint={t('bot.descriptionHint')}
            maxLength={200}
          />
          <TextField
            label={t('bot.instructions')}
            value={soul}
            onChange={setSoul}
            placeholder={t('bot.instructionsPlaceholder')}
            multiline
            rows={5}
          />
          <TextField
            label={t('bot.tags')}
            value={tags}
            onChange={setTags}
            placeholder={t('bot.tagsPlaceholder')}
            hint={t('bot.tagsHint')}
          />
        </section>

        <section className={styles.section}>
          <NewBotAvatarPicker value={avatar} onChange={setAvatar} />
        </section>

        <section className={styles.section}>
          <p className={styles.groupLabel}>{t('bot.socialSection')}</p>
          <TextField
            label={t('bot.level')}
            value={level}
            onChange={setLevel}
            placeholder="0"
            hint={t('bot.levelHint')}
            maxLength={10}
          />
          {!levelValid ? (
            <span className={styles.fieldError}>{t('bot.levelInvalid')}</span>
          ) : null}
          <div className={styles.row}>
            <div className={styles.rowText}>
              <span className={styles.rowLabel}>{t('bot.visibility')}</span>
              <span className={styles.rowHint}>
                {t(VISIBILITY_HINTS[visibility])}
              </span>
            </div>
            <SegmentedControl
              label={t('bot.visibility')}
              value={visibility}
              options={visibilityOptions}
              onChange={setVisibility}
            />
          </div>
          <TextField
            label={t('bot.scope')}
            value={scope}
            onChange={setScope}
            placeholder={t('bot.scopePlaceholder')}
            hint={t('bot.scopeHint')}
            maxLength={64}
          />
          {!scopeValid ? (
            <span className={styles.fieldError}>{t('bot.scopeInvalid')}</span>
          ) : null}
        </section>

        <section className={styles.section}>
          <p className={styles.groupLabel}>{t('bot.sessionSection')}</p>
          <TextField
            label={t('bot.workspace')}
            value={workspace}
            onChange={setWorkspace}
            placeholder={t('bot.workspacePlaceholder')}
            hint={t('bot.workspaceHint')}
          />
          <TextField
            label={t('bot.plugins')}
            value={plugins}
            onChange={setPlugins}
            placeholder={t('bot.pluginsPlaceholder')}
            hint={t('bot.pluginsHint')}
          />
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
