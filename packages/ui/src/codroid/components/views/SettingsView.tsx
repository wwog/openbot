import { useI18n } from '../../i18n'
import type { AppearanceSettings as AppearanceSettingsValue } from '../../model'
import { AppearanceSettings } from '../AppearanceSettings/AppearanceSettings'
import { SettingsGroup } from '../settings/SettingsGroup'
import { SettingsPage } from '../settings/SettingsPage'
import { SettingsRow } from '../settings/SettingsRow'

export interface SettingsViewProps {
  appearance?: AppearanceSettingsValue
  onAppearanceChange?: (next: AppearanceSettingsValue) => void
  version?: string
  className?: string
}

/** 设置视图：外观与关于的组合；调试分区由 DebugView 单独组成。 */
export function SettingsView({
  appearance,
  onAppearanceChange,
  version,
  className,
}: SettingsViewProps) {
  const { t } = useI18n()
  return (
    <SettingsPage title={t('settings.appearance')} className={className}>
      <AppearanceSettings value={appearance} onChange={onAppearanceChange} />

      <SettingsGroup label={t('settings.about')}>
        <SettingsRow label={t('common.version')} value={version ?? '—'} />
        <SettingsRow
          label={t('settings.runtimeEnv')}
          value={t('settings.runtimeValue')}
        />
        <SettingsRow
          label={t('settings.updateChannel')}
          value={t('common.stable')}
        />
      </SettingsGroup>
    </SettingsPage>
  )
}
