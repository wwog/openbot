import {
  defaultAppearance,
  sanitizeAppearance,
  useOptionalAppearance,
} from '../../appearance/AppearanceProvider'
import { useI18n } from '../../i18n'
import type {
  AppearanceSettings as AppearanceSettingsValue,
  DensityOption,
  FontFamilyOption,
  ThemeMode,
} from '../../model'
import { Slider } from '../base'
import type { SegmentedOption } from '../settings/SegmentedControl'
import { SegmentedControl } from '../settings/SegmentedControl'
import { SettingsGroup } from '../settings/SettingsGroup'
import { SettingsRow } from '../settings/SettingsRow'
import styles from './AppearanceSettings.module.css'

/** 主题可选值；文案在组件内按当前语言生成。 */
const THEME_VALUES: readonly ThemeMode[] = ['dark', 'light', 'system']
/** 字体可选值；文案在组件内按当前语言生成。 */
const FONT_VALUES: readonly FontFamilyOption[] = [
  'system',
  'inter',
  'serif',
  'mono',
]
/** 密度可选值；文案在组件内按当前语言生成。 */
const DENSITY_VALUES: readonly DensityOption[] = [
  'compact',
  'comfortable',
  'spacious',
]

export interface AppearanceSettingsProps {
  /** 受控值；省略时读取 AppearanceProvider。 */
  value?: AppearanceSettingsValue
  onChange?: (next: AppearanceSettingsValue) => void
  showPreview?: boolean
  className?: string
}

/** 外观设置：主题、字体、字号与密度，通过 CSS 变量立即生效。 */
export function AppearanceSettings({
  value,
  onChange,
  showPreview = true,
  className,
}: AppearanceSettingsProps) {
  const { t } = useI18n()
  const context = useOptionalAppearance()
  const settings = value ?? context?.settings ?? defaultAppearance

  const themeOptions: Array<SegmentedOption<ThemeMode>> = THEME_VALUES.map(
    (value) => ({
      value,
      label:
        value === 'dark'
          ? t('settings.themeDark')
          : value === 'light'
            ? t('settings.themeLight')
            : t('settings.themeSystem'),
    }),
  )
  const fontOptions: Array<SegmentedOption<FontFamilyOption>> = FONT_VALUES.map(
    (value) => ({
      value,
      label:
        value === 'system'
          ? t('settings.fontSystem')
          : value === 'inter'
            ? t('settings.fontInter')
            : value === 'serif'
              ? t('settings.fontSerif')
              : t('settings.fontMono'),
    }),
  )
  const densityOptions: Array<SegmentedOption<DensityOption>> =
    DENSITY_VALUES.map((value) => ({
      value,
      label:
        value === 'compact'
          ? t('settings.densityCompact')
          : value === 'comfortable'
            ? t('settings.densityComfortable')
            : t('settings.densitySpacious'),
    }))

  const update = (patch: Partial<AppearanceSettingsValue>) => {
    const next = sanitizeAppearance({ ...settings, ...patch })
    if (onChange) {
      onChange(next)
    } else {
      context?.setSettings(next)
    }
  }

  return (
    <div className={className}>
      <SettingsGroup>
        <SettingsRow
          label={t('settings.theme')}
          accessory={
            <SegmentedControl
              label={t('settings.theme')}
              value={settings.theme}
              options={themeOptions}
              onChange={(theme) => update({ theme })}
            />
          }
        />
        <SettingsRow
          label={t('settings.font')}
          accessory={
            <SegmentedControl
              label={t('settings.font')}
              value={settings.fontFamily}
              options={fontOptions}
              onChange={(fontFamily) => update({ fontFamily })}
            />
          }
        />
        <SettingsRow
          label={t('settings.fontSize')}
          value={`${settings.fontSize}px`}
          accessory={
            <span className={styles.rangeSlot}>
              <Slider
                min={12}
                max={18}
                step={1}
                value={settings.fontSize}
                onValueChange={(value) => update({ fontSize: value })}
                aria-label={t('settings.fontSize')}
              />
            </span>
          }
        />
        <SettingsRow
          label={t('settings.density')}
          accessory={
            <SegmentedControl
              label={t('settings.density')}
              value={settings.density}
              options={densityOptions}
              onChange={(density) => update({ density })}
            />
          }
        />
        {showPreview ? (
          <SettingsRow
            label={t('settings.preview')}
            accessory={
              <span
                className={styles.preview}
                style={{ fontSize: settings.fontSize }}
              >
                {t('settings.previewText')}
              </span>
            }
          />
        ) : null}
        <SettingsRow
          label={t('settings.restoreDefaults')}
          onClick={() => {
            if (onChange) {
              onChange(defaultAppearance)
            } else {
              context?.reset()
            }
          }}
        />
      </SettingsGroup>
    </div>
  )
}
