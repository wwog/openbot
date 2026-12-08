import type { CSSProperties, ReactNode } from 'react'
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
} from 'react'
import type {
  AppearanceSettings,
  DensityOption,
  FontFamilyOption,
  ThemeMode,
  ThemeName,
} from '../model'

export const defaultAppearance: AppearanceSettings = {
  theme: 'system',
  fontFamily: 'system',
  fontSize: 14,
  density: 'comfortable',
}

export const FONT_SIZE_MIN = 12
export const FONT_SIZE_MAX = 18

const THEMES: ThemeMode[] = ['dark', 'light', 'system']
const FONTS: FontFamilyOption[] = ['system', 'inter', 'serif', 'mono']
const DENSITIES: DensityOption[] = ['compact', 'comfortable', 'spacious']

/** 把任意输入收敛为合法的外观设置，避免坏值污染主题。 */
export function sanitizeAppearance(
  value?: Partial<AppearanceSettings> | null,
): AppearanceSettings {
  const theme = value?.theme
  const fontFamily = value?.fontFamily
  const density = value?.density
  const fontSize =
    typeof value?.fontSize === 'number' && Number.isFinite(value.fontSize)
      ? Math.min(
          FONT_SIZE_MAX,
          Math.max(FONT_SIZE_MIN, Math.round(value.fontSize)),
        )
      : defaultAppearance.fontSize

  return {
    theme: theme && THEMES.includes(theme) ? theme : defaultAppearance.theme,
    fontFamily:
      fontFamily && FONTS.includes(fontFamily)
        ? fontFamily
        : defaultAppearance.fontFamily,
    fontSize,
    density:
      density && DENSITIES.includes(density)
        ? density
        : defaultAppearance.density,
  }
}

/** 把 system 解析成实际的 dark / light。 */
export function resolveTheme(mode: ThemeMode, prefersDark: boolean): ThemeName {
  if (mode === 'system') return prefersDark ? 'dark' : 'light'
  return mode
}

interface AppearanceContextValue {
  settings: AppearanceSettings
  /** 已解析的主题（dark / light）。 */
  theme: ThemeName
  setSettings: (next: AppearanceSettings) => void
  updateSettings: (patch: Partial<AppearanceSettings>) => void
  reset: () => void
}

const AppearanceContext = createContext<AppearanceContextValue | null>(null)

function prefersDarkMode(): boolean {
  if (typeof window === 'undefined' || !window.matchMedia) return true
  return window.matchMedia('(prefers-color-scheme: dark)').matches
}

export interface AppearanceProviderProps {
  children: ReactNode
  /**
   * 受控值；由宿主状态提供。省略时使用 `initialSettings` 的内部状态，
   * 适用于 Storybook / 截图等一次性渲染。
   */
  settings?: AppearanceSettings
  /** 受控变更回调；与 `settings` 配对使用。 */
  onChange?: (next: AppearanceSettings) => void
  /** 非受控模式的初始值。 */
  initialSettings?: Partial<AppearanceSettings>
  className?: string
  style?: CSSProperties
}

/**
 * 在根元素上挂载 data-theme / data-font / data-density 与 --fs-base，
 * 所有组件通过 CSS 变量继承主题。
 *
 * 组件本身不持久化任何东西：桌面端的设置由 `bi` 写在数据目录，并通过
 * `settings.*` 协议读写；Storybook 用非受控模式渲染即可。
 */
export function AppearanceProvider({
  children,
  settings: controlledSettings,
  onChange,
  initialSettings,
  className,
  style,
}: AppearanceProviderProps) {
  const [internalSettings, setInternalSettings] = useState<AppearanceSettings>(
    () => sanitizeAppearance(initialSettings),
  )
  const settings = sanitizeAppearance(controlledSettings ?? internalSettings)
  const [systemDark, setSystemDark] = useState<boolean>(prefersDarkMode)

  useEffect(() => {
    if (settings.theme !== 'system') return
    if (typeof window === 'undefined' || !window.matchMedia) return
    const query = window.matchMedia('(prefers-color-scheme: dark)')
    const onChange = (event: MediaQueryListEvent) =>
      setSystemDark(event.matches)
    setSystemDark(query.matches)
    query.addEventListener('change', onChange)
    return () => query.removeEventListener('change', onChange)
  }, [settings.theme])

  const commit = useCallback(
    (next: AppearanceSettings) => {
      const sanitized = sanitizeAppearance(next)
      if (controlledSettings) {
        onChange?.(sanitized)
      } else {
        setInternalSettings(sanitized)
      }
    },
    [controlledSettings, onChange],
  )

  const setSettings = useCallback(
    (next: AppearanceSettings) => commit(next),
    [commit],
  )
  const updateSettings = useCallback(
    (patch: Partial<AppearanceSettings>) => commit({ ...settings, ...patch }),
    [commit, settings],
  )
  const reset = useCallback(() => commit(defaultAppearance), [commit])

  const theme = resolveTheme(settings.theme, systemDark)

  const value = useMemo<AppearanceContextValue>(
    () => ({ settings, theme, setSettings, updateSettings, reset }),
    [settings, theme, setSettings, updateSettings, reset],
  )

  const rootStyle = {
    '--fs-base': `${settings.fontSize}px`,
    ...style,
  } as CSSProperties

  return (
    <AppearanceContext.Provider value={value}>
      <div
        className={className ? `appRoot ${className}` : 'appRoot'}
        data-theme={theme}
        data-font={settings.fontFamily}
        data-density={settings.density}
        style={rootStyle}
      >
        {children}
      </div>
    </AppearanceContext.Provider>
  )
}

/** 读取外观上下文；必须在 AppearanceProvider 内使用。 */
export function useAppearance(): AppearanceContextValue {
  const context = useContext(AppearanceContext)
  if (!context) {
    throw new Error('useAppearance 必须在 AppearanceProvider 内使用。')
  }
  return context
}

/** 供需要“可独立预览”的组件使用；无 Provider 时返回 null。 */
export function useOptionalAppearance(): AppearanceContextValue | null {
  return useContext(AppearanceContext)
}
