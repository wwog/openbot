import { FolderIcon, InboxIcon } from '../../icons'
import { t as translate, useI18n } from '../../i18n'
import type { AvatarView } from '../../model'
import { Avatar } from '../Avatar/Avatar'
import { Composer } from '../Composer/Composer'
import styles from './NewSessionView.module.css'

export type NewSessionKind = 'project' | 'free'

export interface NewSessionViewProps {
  kind: NewSessionKind
  /** 项目名，或「自由会话」。 */
  title: string
  /** 补充说明，例如项目路径。 */
  subtitle?: string
  avatar?: AvatarView
  avatarId?: string
  avatarName?: string
  /** 打招呼文案；省略时按本地时间生成。 */
  greeting?: string
  /** 快捷提示；点击后填入输入框，不直接发送。 */
  suggestions?: string[]
  composerValue: string
  onComposerChange: (value: string) => void
  onComposerSubmit: (value: string) => void
  busy?: boolean
  composerDisabled?: boolean
  onCancel: () => void
  className?: string
}

/** 按本地时间给一句招呼，和图片里的「下午好呀」同一个语气。 */
export function greetingForNow(now = new Date()): string {
  const hour = now.getHours()
  if (hour < 5) return translate('settings.greetingNight')
  if (hour < 11) return translate('settings.greetingMorning')
  if (hour < 14) return translate('settings.greetingNoon')
  if (hour < 18) return translate('settings.greetingAfternoon')
  return translate('settings.greetingEvening')
}

/**
 * 新会话草稿页：还没落库的会话。
 *
 * 侧栏的「+」只推入这一页，不发创建请求；第一条消息提交后才创建 session，
 * 随后路由根页换成真正的聊天视图。这样取消/返回不会留下空会话。
 */
export function NewSessionView({
  kind,
  title,
  subtitle,
  avatar,
  avatarId,
  avatarName,
  greeting,
  suggestions = [],
  composerValue,
  onComposerChange,
  onComposerSubmit,
  busy = false,
  composerDisabled = false,
  onCancel,
  className,
}: NewSessionViewProps) {
  const { t } = useI18n()
  const ContextIcon = kind === 'project' ? FolderIcon : InboxIcon

  return (
    <div className={[styles.view, className ?? ''].filter(Boolean).join(' ')}>
      <div className={styles.stage}>
        {/* <button
          type="button"
          className={styles.cancel}
          aria-label="取消新会话"
          onClick={onCancel}
        >
          取消
        </button> */}

        <div className={styles.hero}>
          <Avatar
            id={avatarId ?? 'new-session'}
            name={avatarName ?? title}
            imageUrl={avatar?.imageUrl}
            emoji={avatar?.emoji}
            color={avatar?.color}
            shape={avatar?.shape}
            eye={avatar?.eye}
            size={52}
          />
          <h1 className={styles.greeting}>{greeting ?? greetingForNow()}</h1>
          <p className={styles.context}>
            <span className={styles.contextIcon} aria-hidden="true">
              <ContextIcon size={13} />
            </span>
            <span className={styles.contextTitle}>{title}</span>
            {subtitle ? (
              <>
                <span className={styles.separator} aria-hidden="true">
                  ·
                </span>
                <span className={styles.contextSubtitle}>{subtitle}</span>
              </>
            ) : null}
          </p>
        </div>

        <div className={styles.composerBlock}>
          <Composer
            className={styles.composer}
            value={composerValue}
            onChange={onComposerChange}
            onSubmit={onComposerSubmit}
            busy={busy}
            disabled={composerDisabled}
            placeholder={t('settings.newSessionComposerPlaceholder')}
            autoFocus
            // 草稿页是推入路由：等 360ms 入栈动画结束再聚焦，避免整页越界。
            autoFocusDelay={420}
          />
          {suggestions.length > 0 ? (
            <div className={styles.suggestions}>
              {suggestions.map((suggestion) => (
                <button
                  key={suggestion}
                  type="button"
                  className={styles.suggestion}
                  onClick={() => onComposerChange(suggestion)}
                >
                  {suggestion}
                </button>
              ))}
            </div>
          ) : null}
        </div>
      </div>
    </div>
  )
}
