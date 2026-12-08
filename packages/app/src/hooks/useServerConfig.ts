// 服务端地址来自 Electron preload 白名单；浏览器/Storybook 下退回本地默认值。

import { useCallback, useEffect, useMemo, useState } from 'react';
import { createServerClient, type ServerClient } from '../protocol/server';

export const DEFAULT_API_BASE = 'http://127.0.0.1:8787';

export interface HostBridge {
  getServerConfig(): Promise<{ apiBase: string }>;
}

export interface ServerConfigState {
  apiBase: string;
  ready: boolean;
}

export async function resolveApiBase(bridge?: HostBridge): Promise<string> {
  if (!bridge) return DEFAULT_API_BASE;
  try {
    const config = await bridge.getServerConfig();
    return config.apiBase || DEFAULT_API_BASE;
  } catch {
    // 宿主桥不可用时仍允许以默认地址运行，不能让窗口空白。
    return DEFAULT_API_BASE;
  }
}

export function useServerConfig(
  bridge: HostBridge | undefined = typeof window === 'undefined' ? undefined : window.openbot,
): ServerConfigState & { reload: () => void } {
  const [state, setState] = useState<ServerConfigState>({
    apiBase: DEFAULT_API_BASE,
    ready: false,
  });

  const load = useCallback(() => {
    let active = true;
    void resolveApiBase(bridge).then((apiBase) => {
      if (active) setState({ apiBase, ready: true });
    });
    return () => {
      active = false;
    };
  }, [bridge]);

  useEffect(() => load(), [load]);

  return { ...state, reload: () => void load() };
}

/** 应用层装配协议 client 的唯一位置；组件与视图永远拿不到 fetch/EventSource。 */
export function useServerClient(): ServerClient | null {
  const config = useServerConfig();
  return useMemo(
    () => (config.ready ? createServerClient(config.apiBase) : null),
    [config.ready, config.apiBase],
  );
}
