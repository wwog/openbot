// 轻量 i18n：模块级当前语言 + React 上下文订阅。
//
// 只支持中英文。词典是纯数据（见 `messages/`），组件在渲染期用 `useI18n()`
// 订阅语言变化；不在组件里的代码（数据映射、操作提示）直接调用 `t()`。
// 语言本身属于客户端设置，由 `bi` 的 `settings.json` 持久化，这里不留副本。

import type { ReactNode } from 'react'
import { createContext, useContext, useMemo } from 'react'
import { en, type MessageKey, zhCN } from './messages'

export type Locale = 'zh-CN' | 'en'

export const SUPPORTED_LOCALES: ReadonlyArray<{
  value: Locale
  label: string
}> = [
  { value: 'zh-CN', label: '中文' },
  { value: 'en', label: 'English' },
]

export const DEFAULT_LOCALE: Locale = 'zh-CN'

const catalogs: Record<Locale, Record<MessageKey, string>> = {
  'zh-CN': zhCN,
  en,
}

export type MessageParams = Record<string, string | number>

let activeLocale: Locale = DEFAULT_LOCALE

/** 切换模块级语言；由 `I18nProvider` 在渲染期调用。 */
export function setLocale(locale: Locale): void {
  activeLocale = locale
}

export function getLocale(): Locale {
  return activeLocale
}

function interpolate(template: string, params?: MessageParams): string {
  if (!params) {
    return template
  }
  return template.replace(/\{(\w+)\}/g, (match, name: string) => {
    const value = params[name]
    return value === undefined ? match : String(value)
  })
}

/** 取当前语言文案；缺键时回落到中文，再回落到键名。 */
export function t(key: MessageKey, params?: MessageParams): string {
  const template =
    catalogs[activeLocale][key] ?? catalogs[DEFAULT_LOCALE][key] ?? key
  return interpolate(template, params)
}

/** 所有以 `_one` 结尾的键去掉后缀后的基名，例如 `common.daysAgo`。 */
export type PluralBaseKey = {
  [K in MessageKey]: K extends `${infer Base}_one` ? Base : never
}[MessageKey]

/** 按数量选择 `_one` / `_other`；中文两条文本相同。 */
export function tn(
  base: PluralBaseKey,
  count: number,
  params?: MessageParams,
): string {
  const key = `${base}_${count === 1 ? 'one' : 'other'}` as MessageKey
  return t(key, { count, ...params })
}

interface I18nContextValue {
  locale: Locale
  t: typeof t
  tn: typeof tn
}

const I18nContext = createContext<I18nContextValue>({
  locale: DEFAULT_LOCALE,
  t,
  tn,
})

/** 订阅当前语言；组件内请用它，而不是直接调用模块级 `t()`。 */
export function useI18n(): I18nContextValue {
  return useContext(I18nContext)
}

export interface I18nProviderProps {
  locale?: Locale
  children: ReactNode
}

/**
 * 受控语言上下文。
 *
 * 宿主（桌面渲染层）把 `settings.json` 里的语言传进来；Storybook 等一次性
 * 渲染省略 `locale` 时使用中文。语言切换会先同步模块级语言再渲染子树，
 * 保证这一帧的 `t()` 已经是新文案。
 */
export function I18nProvider({
  locale = DEFAULT_LOCALE,
  children,
}: I18nProviderProps) {
  setLocale(locale)
  const value = useMemo(() => ({ locale, t, tn }), [locale])
  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>
}
