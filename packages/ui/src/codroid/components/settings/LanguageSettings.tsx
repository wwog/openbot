import { type Locale, SUPPORTED_LOCALES, useI18n } from '../../i18n'
import {
  SegmentedControl,
  type SegmentedOption,
} from '../settings/SegmentedControl'
import { SettingsGroup } from './SettingsGroup'
import { SettingsRow } from './SettingsRow'

export interface LanguageSettingsProps {
  /** 受控语言；省略时使用当前 i18n 上下文。 */
  value?: Locale
  onChange?: (locale: Locale) => void
  className?: string
}

/** 语言设置：只提供中文与 English，切换后立即重渲染整棵子树。 */
export function LanguageSettings({
  value,
  onChange,
  className,
}: LanguageSettingsProps) {
  const { locale, t } = useI18n()
  const current = value ?? locale
  const options: Array<SegmentedOption<Locale>> = SUPPORTED_LOCALES.map(
    (item) => ({ value: item.value, label: item.label }),
  )

  return (
    <div className={className}>
      <SettingsGroup>
        <SettingsRow
          label={t('settings.language')}
          accessory={
            <SegmentedControl
              label={t('settings.language')}
              value={current}
              options={options}
              onChange={(next) => onChange?.(next)}
            />
          }
        />
      </SettingsGroup>
    </div>
  )
}
