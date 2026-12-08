// 服务器配置摘要：设置页读取一次，用于展示当前供应商。
// 配置只在进程启动时变化，因此不轮询；用户可在页面上手动刷新。

import { useCallback, useEffect, useState } from 'react';
import type { ServerInfoWire, WorkspaceClient } from '../protocol/workspace';

export interface ServerInfoState {
  info: ServerInfoWire | null;
  loading: boolean;
  error: string | null;
  reload: () => void;
}

export function useServerInfo(client: WorkspaceClient | null): ServerInfoState {
  const [info, setInfo] = useState<ServerInfoWire | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [tick, setTick] = useState(0);

  const reload = useCallback(() => setTick((value) => value + 1), []);

  useEffect(() => {
    if (!client) {
      setLoading(false);
      return undefined;
    }
    let active = true;
    setLoading(true);
    client
      .getServerInfo()
      .then((next) => {
        if (!active) return;
        setInfo(next);
        setError(null);
        setLoading(false);
      })
      .catch((failure: unknown) => {
        if (!active) return;
        setError(
          failure instanceof Error ? failure.message : '服务器信息加载失败',
        );
        setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [client, tick]);

  return { info, loading, error, reload };
}
