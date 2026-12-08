import { useEffect, useState } from 'react'
import { CheckIcon } from '../../icons'
import { t as translate, useI18n } from '../../i18n'
import type { ConnectionState, DebugEndpoint } from '../../model'
import { Button, Input } from '../base'
import { StatusDot, statusLabel } from '../StatusDot/StatusDot'
import styles from './DebugView.module.css'
import { SettingsGroup } from './SettingsGroup'
import { SettingsPage } from './SettingsPage'
import { SettingsRow } from './SettingsRow'
import { Switch } from '../Switch/Switch'

function maskToken(token: string): string {
  if (!token) return translate('common.notSet')
  if (token.length <= 8) return '••••••••'
  return `${token.slice(0, 4)}••••${token.slice(-4)}`
}

export interface DebugConnection {
  url: string
  ws?: string
  token: string
}

export interface DebugViewProps {
  connection: DebugConnection
  status: ConnectionState
  server?: string
  protocol?: string
  features: string[]
  onRestart?: () => void
  onReconnect?: () => void
  onSaveEndpoint?: (endpoint: {
    http: string
    ws: string
    token: string
  }) => void
  endpoint?: DebugEndpoint
  onResetEndpoint?: () => void
  className?: string
}

/**
 * 调试视图：本地服务地址、令牌、能力与端点设置。
 * 与外观、关于同级，作为设置页的一部分，不再以弹窗呈现。
 */
export function DebugView({
  connection,
  status,
  server,
  protocol,
  features,
  onRestart,
  onReconnect,
  onSaveEndpoint,
  endpoint,
  onResetEndpoint,
  className,
}: DebugViewProps) {
  const { t } = useI18n()
  const [revealed, setRevealed] = useState(false)
  const [http, setHttp] = useState(endpoint?.http ?? connection.url)
  const [ws, setWs] = useState(endpoint?.ws ?? connection.ws ?? '')
  const [token, setToken] = useState(endpoint?.token ?? connection.token)

  // 保存端点或恢复默认会改变传入值；同步回编辑框，避免显示旧草稿。
  useEffect(() => {
    setHttp(endpoint?.http ?? connection.url)
    setWs(endpoint?.ws ?? connection.ws ?? '')
    setToken(endpoint?.token ?? connection.token)
  }, [
    endpoint?.http,
    endpoint?.ws,
    endpoint?.token,
    connection.url,
    connection.ws,
    connection.token,
  ])

  const saveEndpoint = () => onSaveEndpoint?.({ http, ws, token })

  return (
    <SettingsPage title={t('settings.debug')} className={className}>
      <SettingsGroup label={t('settings.connection')}>
        <SettingsRow
          label={t('common.status')}
          accessory={
            <span className={styles.status}>
              <StatusDot status={status} size={8} label={statusLabel(status)} />
              <span>{statusLabel(status)}</span>
            </span>
          }
        />
        <SettingsRow
          label={t('settings.httpAddress')}
          accessory={<span className={styles.mono}>{connection.url}</span>}
        />
        {connection.ws ? (
          <SettingsRow
            label="WebSocket"
            accessory={<span className={styles.mono}>{connection.ws}</span>}
          />
        ) : null}
        <SettingsRow
          label={t('settings.token')}
          accessory={
            <span className={styles.tokenWrap}>
              <span className={styles.mono}>
                {revealed ? connection.token : maskToken(connection.token)}
              </span>
              <button
                type="button"
                className={styles.reveal}
                aria-pressed={revealed}
                onClick={() => setRevealed((value) => !value)}
              >
                {revealed ? t('settings.hide') : t('settings.show')}
              </button>
            </span>
          }
        />
      </SettingsGroup>

      {server || protocol ? (
        <SettingsGroup label={t('settings.server')}>
          {server ? (
            <SettingsRow label={t('settings.service')} value={server} />
          ) : null}
          {protocol ? (
            <SettingsRow label={t('settings.protocol')} value={protocol} />
          ) : null}
        </SettingsGroup>
      ) : null}

      <SettingsGroup label={t('settings.capabilities')}>
        {features.length === 0 ? (
          <SettingsRow label={t('settings.noCapabilities')} />
        ) : (
          features.map((feature) => (
            <SettingsRow
              key={feature}
              label={feature}
              accessory={
                <CheckIcon size={13} style={{ color: 'var(--success)' }} />
              }
            />
          ))
        )}
      </SettingsGroup>

      <SettingsGroup label={t('settings.endpoint')}>
        <SettingsRow
          label="HTTP"
          accessory={
            <Input
              className={styles.input}
              size="sm"
              value={http}
              onValueChange={setHttp}
              aria-label={t('settings.httpEndpoint')}
              spellCheck={false}
            />
          }
        />
        <SettingsRow
          label="WebSocket"
          accessory={
            <Input
              className={styles.input}
              size="sm"
              value={ws}
              onValueChange={setWs}
              aria-label={t('settings.wsEndpoint')}
              spellCheck={false}
            />
          }
        />
        <SettingsRow
          label={t('settings.token')}
          accessory={
            <Input
              className={styles.input}
              size="sm"
              value={token}
              onValueChange={setToken}
              aria-label={t('settings.serviceToken')}
              spellCheck={false}
            />
          }
        />
        <SettingsRow
          label={t('settings.saveEndpoint')}
          accessory={
            <Button
              variant="filled"
              size="sm"
              onClick={saveEndpoint}
              disabled={!onSaveEndpoint}
            >
              {t('common.save')}
            </Button>
          }
        />
      </SettingsGroup>

      <SettingsGroup label={t('settings.debugActions')}>
        <SettingsRow
          label={t('settings.restartService')}
          onClick={onRestart}
          disabled={!onRestart}
        />
        <SettingsRow
          label={t('settings.reconnect')}
          onClick={onReconnect}
          disabled={!onReconnect}
        />
        <SettingsRow
          label={t('settings.resetEndpoint')}
          onClick={onResetEndpoint}
          disabled={!onResetEndpoint}
          destructive
        />
      </SettingsGroup>
    </SettingsPage>
  )
}
