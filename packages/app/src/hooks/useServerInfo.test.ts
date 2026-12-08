// useServerInfo：成功加载、失败上报与手动刷新；不发起真实网络请求。

import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { ServerInfoWire, WorkspaceClient } from '../protocol/workspace';
import { useServerInfo } from './useServerInfo';

const INFO: ServerInfoWire = {
  provider: 'deepseek',
  model: 'deepseek-chat',
  protocol: 'chat_completions',
  base_url: 'https://api.deepseek.com',
  api_key_configured: true,
  workspace: '/tmp/ws',
  agent: 'coder/v1',
};

function clientWith(getServerInfo: () => Promise<ServerInfoWire>): WorkspaceClient {
  return { getServerInfo } as unknown as WorkspaceClient;
}

describe('useServerInfo', () => {
  it('loads the server summary', async () => {
    const client = clientWith(async () => INFO);
    const { result } = renderHook(() => useServerInfo(client));
    expect(result.current.loading).toBe(true);
    await waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.info?.provider).toBe('deepseek');
    expect(result.current.error).toBeNull();
  });

  it('reports failure and can reload', async () => {
    let calls = 0;
    const getServerInfo = async (): Promise<ServerInfoWire> => {
      calls += 1;
      if (calls === 1) throw new Error('网关离线');
      return INFO;
    };
    const client = clientWith(getServerInfo);
    const { result } = renderHook(() => useServerInfo(client));
    await waitFor(() => expect(result.current.error).toBe('网关离线'));

    act(() => result.current.reload());
    await waitFor(() => expect(result.current.info?.provider).toBe('deepseek'));
    expect(result.current.error).toBeNull();
    expect(calls).toBe(2);
  });
});
