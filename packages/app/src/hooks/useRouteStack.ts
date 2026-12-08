// 路由栈状态：入栈从右追加，出栈先标记 exiting 再按 deadline 移除。
// 紧凑布局下左导航变成栈的根层级，桌面布局下导航留在独立侧栏。

import { useCallback, useEffect, useRef, useState } from 'react';
import type { RouteFrame } from '@openbot/ui';

export const COMPACT_BREAKPOINT = 720;
export const EXIT_DURATION_MS = 180;

export function isCompactWidth(width: number): boolean {
  return width <= COMPACT_BREAKPOINT;
}

export function composeFrames(
  compact: boolean,
  navFrame: RouteFrame,
  chatFrames: RouteFrame[],
): RouteFrame[] {
  if (!compact) return chatFrames;
  return [navFrame, ...chatFrames];
}

export function useCompactWidth(): boolean {
  const [compact, setCompact] = useState(() =>
    typeof window === 'undefined' ? false : isCompactWidth(window.innerWidth),
  );
  useEffect(() => {
    if (typeof window === 'undefined') return undefined;
    const onChange = () => setCompact(isCompactWidth(window.innerWidth));
    window.addEventListener('resize', onChange);
    return () => window.removeEventListener('resize', onChange);
  }, []);
  return compact;
}

export interface RouteStackState {
  frames: RouteFrame[];
  canBack: boolean;
  push: (frame: RouteFrame) => void;
  pop: () => void;
}

export function useRouteStack(options: {
  compact: boolean;
  navFrame: RouteFrame;
  initialChat: RouteFrame;
}): RouteStackState {
  const { compact, navFrame, initialChat } = options;
  // nav 在紧凑布局里是真实栈帧，必须参与 pop；否则返回键可点却不生效。
  const [frames, setFrames] = useState<RouteFrame[]>(() =>
    composeFrames(compact, navFrame, [initialChat]),
  );
  const timers = useRef<Set<ReturnType<typeof setTimeout>>>(new Set());

  useEffect(() => {
    setFrames((previous) => {
      const hasNav = previous.some((frame) => frame.id === navFrame.id);
      if (compact && !hasNav) return [navFrame, ...previous];
      if (!compact && hasNav) {
        return previous.filter((frame) => frame.id !== navFrame.id);
      }
      return previous;
    });
  }, [compact, navFrame.id]);

  useEffect(
    () => () => {
      // 卸载时清掉所有退出定时器，避免对已销毁组件 setState。
      timers.current.forEach(clearTimeout);
      timers.current.clear();
    },
    [],
  );

  const push = useCallback((frame: RouteFrame) => {
    setFrames((previous) => [...previous, frame]);
  }, []);

  const pop = useCallback(() => {
    setFrames((previous) => {
      if (previous.length <= 1) return previous;
      const top = previous.at(-1);
      if (!top) return previous;
      const timer = setTimeout(() => {
        timers.current.delete(timer);
        setFrames((current) => current.filter((frame) => frame.id !== top.id));
      }, EXIT_DURATION_MS);
      timers.current.add(timer);
      return [...previous.slice(0, -1), { ...top, exiting: true }];
    });
  }, []);

  return {
    frames,
    canBack: frames.length > 1,
    push,
    pop,
  };
}
