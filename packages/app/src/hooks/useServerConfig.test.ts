import { renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { DEFAULT_API_BASE, resolveApiBase, useServerConfig } from './useServerConfig';

describe('resolveApiBase', () => {
  it('falls back when no host bridge exists', async () => {
    await expect(resolveApiBase()).resolves.toBe(DEFAULT_API_BASE);
  });

  it('uses the address provided by the preload bridge', async () => {
    const bridge = { getServerConfig: async () => ({ apiBase: 'http://127.0.0.1:9999' }) };
    await expect(resolveApiBase(bridge)).resolves.toBe('http://127.0.0.1:9999');
  });

  it('degrades to the default when the bridge throws', async () => {
    const bridge = {
      getServerConfig: async () => {
        throw new Error('no bridge');
      },
    };
    await expect(resolveApiBase(bridge)).resolves.toBe(DEFAULT_API_BASE);
  });
});

describe('useServerConfig', () => {
  it('becomes ready with the bridged address', async () => {
    const bridge = { getServerConfig: async () => ({ apiBase: 'http://127.0.0.1:9001' }) };
    const { result } = renderHook(() => useServerConfig(bridge));
    await waitFor(() => expect(result.current.ready).toBe(true));
    expect(result.current.apiBase).toBe('http://127.0.0.1:9001');
  });
});
