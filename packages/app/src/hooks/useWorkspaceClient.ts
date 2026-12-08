// 协议 client 的装配点：沿用 useServerConfig 提供的网关地址。
// 与旧 useServerClient 并存：旧骨架的测试继续使用最小 client，这里只服务新界面。

import { useMemo } from 'react';
import { createWorkspaceClient, type WorkspaceClient } from '../protocol/workspace';
import { useServerConfig } from './useServerConfig';

export function useWorkspaceClient(): WorkspaceClient | null {
  const config = useServerConfig();
  return useMemo(
    () => (config.ready ? createWorkspaceClient(config.apiBase) : null),
    [config.ready, config.apiBase],
  );
}
