// useWorkspaceClient 的装配测试：config 就绪前为 null，就绪后给出完整 client。
// 只验证形状，不发起网络请求。

import { renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { useWorkspaceClient } from './useWorkspaceClient';

describe('useWorkspaceClient', () => {
  it('returns a client after server config resolves', async () => {
    const { result } = renderHook(() => useWorkspaceClient());
    expect(result.current).toBeNull();
    await waitFor(() => expect(result.current).not.toBeNull());
    expect(typeof result.current?.listSessions).toBe('function');
    expect(typeof result.current?.subscribe).toBe('function');
  });
});
