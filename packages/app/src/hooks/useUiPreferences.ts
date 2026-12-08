// 客户端 UI 偏好：语言与外观。只属于本机界面，不写入服务端。
// 通过 localStorage 持久化（Electron file:// 与浏览器开发页都适用），
// 语言切换由 I18nProvider 消费，外观由 AppearanceProvider 消费。

import { useCallback, useEffect, useState } from 'react';
import { Codroid } from '@openbot/ui';

export type AppLocale = Codroid.Locale;
export type AppAppearance = Codroid.AppearanceSettings;

export interface UiPreferences {
  locale: AppLocale;
  appearance: AppAppearance;
}

const STORAGE_KEY = 'openbot.ui.v1';

const DEFAULTS: UiPreferences = {
  locale: 'zh-CN',
  appearance: Codroid.defaultAppearance,
};

function isLocale(value: unknown): value is AppLocale {
  return value === 'zh-CN' || value === 'en';
}

/** 读取本机偏好；坏值一律回落到默认，避免旧版本数据把界面卡死。 */
export function readUiPreferences(): UiPreferences {
  if (typeof window === 'undefined') return DEFAULTS;
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return DEFAULTS;
    const parsed = JSON.parse(raw) as Partial<UiPreferences>;
    return {
      locale: isLocale(parsed.locale) ? parsed.locale : DEFAULTS.locale,
      appearance: Codroid.sanitizeAppearance(parsed.appearance),
    };
  } catch {
    return DEFAULTS;
  }
}

export interface UiPreferencesState extends UiPreferences {
  setLocale: (locale: AppLocale) => void;
  setAppearance: (appearance: AppAppearance) => void;
}

export function useUiPreferences(): UiPreferencesState {
  const [preferences, setPreferences] = useState<UiPreferences>(readUiPreferences);

  useEffect(() => {
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(preferences));
    } catch {
      // 隐私模式或存储配额满时只丢失持久化，不影响本次会话。
    }
  }, [preferences]);

  const setLocale = useCallback((locale: AppLocale) => {
    setPreferences((current) => ({ ...current, locale }));
  }, []);

  const setAppearance = useCallback((appearance: AppAppearance) => {
    setPreferences((current) => ({
      ...current,
      appearance: Codroid.sanitizeAppearance(appearance),
    }));
  }, []);

  return { ...preferences, setLocale, setAppearance };
}
