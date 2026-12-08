// useUiPreferences：默认值、语言切换与持久化恢复。

import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { readUiPreferences, useUiPreferences } from './useUiPreferences';

describe('useUiPreferences', () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it('starts with Chinese and the default appearance', () => {
    const { result } = renderHook(() => useUiPreferences());
    expect(result.current.locale).toBe('zh-CN');
    expect(result.current.appearance.theme).toBe('system');
  });

  it('persists a language switch and restores it', () => {
    const first = renderHook(() => useUiPreferences());
    act(() => first.result.current.setLocale('en'));
    expect(readUiPreferences().locale).toBe('en');

    first.unmount();
    const second = renderHook(() => useUiPreferences());
    expect(second.result.current.locale).toBe('en');
  });

  it('sanitizes an invalid appearance value', () => {
    const { result } = renderHook(() => useUiPreferences());
    act(() =>
      result.current.setAppearance({
        theme: 'light',
        fontFamily: 'mono',
        fontSize: 99,
        density: 'compact',
      }),
    );
    expect(result.current.appearance.fontSize).toBe(18);
    expect(result.current.appearance.fontFamily).toBe('mono');
  });
});
