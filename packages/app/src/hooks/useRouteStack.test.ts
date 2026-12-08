import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  COMPACT_BREAKPOINT,
  composeFrames,
  EXIT_DURATION_MS,
  isCompactWidth,
  useRouteStack,
} from './useRouteStack';

const nav = { id: 'nav', title: 'Bot', kind: 'nav' } as const;
const chat = { id: 'chat', title: 'Code Engineer', kind: 'chat' } as const;
const detail = { id: 'detail', title: 'Detail', kind: 'detail' } as const;

afterEach(() => vi.useRealTimers());

describe('layout invariants', () => {
  it('uses one breakpoint for both 375px and 1440px', () => {
    expect(isCompactWidth(375)).toBe(true);
    expect(isCompactWidth(1440)).toBe(false);
    expect(isCompactWidth(COMPACT_BREAKPOINT)).toBe(true);
  });

  it('keeps nav out of the desktop stack', () => {
    expect(composeFrames(false, nav, [chat])).toEqual([chat]);
  });

  it('makes nav the root frame on compact layouts', () => {
    expect(composeFrames(true, nav, [chat])).toEqual([nav, chat]);
  });
});

describe('useRouteStack', () => {
  it('appends pushed frames to the right', () => {
    const { result } = renderHook(() =>
      useRouteStack({ compact: false, navFrame: nav, initialChat: chat }),
    );
    expect(result.current.frames).toEqual([chat]);
    act(() => result.current.push(detail));
    expect(result.current.frames.map((frame) => frame.id)).toEqual(['chat', 'detail']);
    expect(result.current.canBack).toBe(true);
  });

  it('marks the top frame as exiting and removes it at the deadline', () => {
    vi.useFakeTimers();
    const { result } = renderHook(() =>
      useRouteStack({ compact: false, navFrame: nav, initialChat: chat }),
    );
    act(() => result.current.push(detail));
    act(() => result.current.pop());
    expect(result.current.frames.at(-1)?.exiting).toBe(true);
    act(() => vi.advanceTimersByTime(EXIT_DURATION_MS));
    expect(result.current.frames.map((frame) => frame.id)).toEqual(['chat']);
  });

  it('never pops the last chat frame', () => {
    const { result } = renderHook(() =>
      useRouteStack({ compact: false, navFrame: nav, initialChat: chat }),
    );
    act(() => result.current.pop());
    expect(result.current.frames).toEqual([chat]);
    expect(result.current.canBack).toBe(false);
  });

  it('pops back to the nav root on compact layouts', () => {
    vi.useFakeTimers();
    const { result } = renderHook(() =>
      useRouteStack({ compact: true, navFrame: nav, initialChat: chat }),
    );
    expect(result.current.frames.map((frame) => frame.id)).toEqual(['nav', 'chat']);
    expect(result.current.canBack).toBe(true);
    act(() => result.current.pop());
    act(() => vi.advanceTimersByTime(EXIT_DURATION_MS));
    expect(result.current.frames.map((frame) => frame.id)).toEqual(['nav']);
    expect(result.current.canBack).toBe(false);
  });

  it('inserts the nav root when the viewport becomes compact', () => {
    const { result, rerender } = renderHook(
      ({ compact }: { compact: boolean }) =>
        useRouteStack({ compact, navFrame: nav, initialChat: chat }),
      { initialProps: { compact: false } },
    );
    expect(result.current.frames.map((frame) => frame.id)).toEqual(['chat']);
    rerender({ compact: true });
    expect(result.current.frames.map((frame) => frame.id)).toEqual(['nav', 'chat']);
  });
});
