import type { ReactNode } from 'react'
import { useI18n } from '../../i18n'
import { ChevronLeftIcon, InfoIcon } from '../../icons'
import type { AvatarView, PresenceStatus } from '../../model'
import { Avatar } from '../Avatar/Avatar'
import { Glass } from '../base'
import { statusLabel } from '../StatusDot/StatusDot'
import styles from './ConversationHeader.module.css'

export interface ConversationHeaderProps {
  title: string
  /** 项目或上下文，显示在名称之后。 */
  subtitle?: string
  avatar?: AvatarView
  avatarId?: string
  avatarName?: string
  status?: PresenceStatus
  actions?: ReactNode
  /** 信息按钮：打开资料页。 */
  onInfo?: () => void
  /** 返回键。传了才出现，位置在胶囊内侧左端。 */
  onBack?: () => void
  /** 路由栈正在推入 / 返回 / 拖动：临时关掉胶囊的实时模糊。 */
  animating?: boolean
  className?: string
}

/**
 * 顶部身份胶囊：整条头部就是一枚胶囊，返回键在胶囊内侧左端。
 *
 * 这是全应用唯一的顶部栏——每个路由页只登记「胶囊里显示什么」，由路由栈
 * 统一渲染，所以切页时胶囊不会重排、也不会出现两套头部。
 */
export function ConversationHeader({
  title,
  subtitle,
  avatar,
  avatarId = 'session',
  avatarName,
  status,
  actions,
  onInfo,
  onBack,
  animating = false,
  className,
}: ConversationHeaderProps) {
  const { t } = useI18n()
  const identity = (
    <>
      {avatar || status ? (
        <span className={styles.avatarWrap}>
          <Avatar
            id={avatarId}
            name={avatarName ?? title}
            imageUrl={avatar?.imageUrl}
            emoji={avatar?.emoji}
            color={avatar?.color}
            shape={avatar?.shape}
            eye={avatar?.eye}
            size={26}
            running={status === 'busy'}
            idleBlink
          />
        </span>
      ) : null}
      <span className={styles.title}>{title}</span>
      {subtitle ? (
        <span className={styles.subtitle} title={subtitle}>
          {subtitle}
        </span>
      ) : null}
      {status ? <span className="srOnly">{statusLabel(status)}</span> : null}
    </>
  )

  return (
    <header
      className={[styles.header, className ?? ''].filter(Boolean).join(' ')}
    >
      <Glass
        className={styles.capsule}
        data-has-back={onBack ? 'true' : undefined}
        data-animating={animating ? 'true' : undefined}
      >
        {onBack ? (
          <button
            type="button"
            className={styles.back}
            onClick={onBack}
            aria-label={t('common.back')}
            title={t('common.back')}
          >
            <ChevronLeftIcon size={16} />
          </button>
        ) : null}

        {/* 点头像和名字就进资料页；没有资料页时只是静态文字。 */}
        {onInfo ? (
          <button
            type="button"
            className={styles.identity}
            onClick={onInfo}
            aria-label={t('bot.openProfile', { name: title })}
            title={t('bot.profile')}
          >
            {identity}
          </button>
        ) : (
          <div className={styles.identity}>{identity}</div>
        )}

        {actions}
        {onInfo ? (
          <button
            type="button"
            className={styles.info}
            onClick={onInfo}
            aria-label={t('bot.sessionInfo')}
            title={t('bot.sessionInfo')}
          >
            <InfoIcon size={15} />
          </button>
        ) : null}
      </Glass>
    </header>
  )
}
