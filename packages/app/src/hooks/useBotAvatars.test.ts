// useBotAvatars：默认空表、写入后跨挂载恢复、坏数据回落。

import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { readBotAvatars, useBotAvatars } from './useBotAvatars';

describe('useBotAvatars', () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it('starts empty', () => {
    const { result } = renderHook(() => useBotAvatars());
    expect(result.current.avatars).toEqual({});
  });

  it('persists a bot avatar and restores it', () => {
    const first = renderHook(() => useBotAvatars());
    act(() =>
      first.result.current.setAvatar('bot1', {
        color: '#c98a6b',
        shape: 3,
      }),
    );
    expect(readBotAvatars().bot1).toEqual({ color: '#c98a6b', shape: 3 });

    first.unmount();
    const second = renderHook(() => useBotAvatars());
    expect(second.result.current.avatars.bot1).toEqual({
      color: '#c98a6b',
      shape: 3,
    });
  });

  it('falls back to an empty map on invalid storage', () => {
    window.localStorage.setItem('openbot.botAvatars.v1', '{"bot1":{"shape":"oops"}}');
    expect(readBotAvatars()).toEqual({});
  });
});
