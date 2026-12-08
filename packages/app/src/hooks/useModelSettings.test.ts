// useModelSettings：加载、保存供应商与默认模型回滚。

import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type {
  ModelDefaultsWire,
  ProviderDraftWire,
  ProviderWire,
  WorkspaceClient,
} from '../protocol/workspace';
import { useModelSettings } from './useModelSettings';

const PROVIDER: ProviderWire = {
  id: 'deepseek',
  name: 'DeepSeek',
  api: 'anthropic',
  baseUrl: 'https://api.deepseek.com/anthropic',
  apiKey: '',
  enabled: true,
  models: [
    {
      id: 'deepseek-chat',
      contextWindow: 128000,
      maxOutputTokens: 8192,
      enabled: true,
    },
  ],
};

function fakeClient(overrides: Partial<WorkspaceClient> = {}): WorkspaceClient {
  return {
    listProviders: async () => [PROVIDER],
    listModels: async () => [{ provider: 'deepseek', model: 'deepseek-chat' }],
    getModelDefaults: async () => ({
      defaultModel: { provider: 'deepseek', model: 'deepseek-chat' },
      fastModel: null,
    }),
    saveProvider: async (draft: ProviderDraftWire) => ({
      ...PROVIDER,
      id: draft.id ?? 'new',
      name: draft.name,
      api: draft.api,
      baseUrl: draft.baseUrl,
      enabled: draft.enabled,
      models: draft.models,
    }),
    deleteProvider: async () => undefined,
    saveModelDefaults: async (defaults: ModelDefaultsWire) => defaults,
    discoverModels: async () => ({ models: [] }),
    testModel: async () => ({ ok: true }),
    ...overrides,
  } as unknown as WorkspaceClient;
}

describe('useModelSettings', () => {
  it('loads providers, choices and defaults', async () => {
    // client 必须稳定：每次 render 新建对象会让 reload 的依赖变化，effect 无限重跑。
    const client = fakeClient();
    const { result } = renderHook(() => useModelSettings(client));
    await waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.providers[0]?.id).toBe('deepseek');
    expect(result.current.choices[0]?.value).toBe('deepseek/deepseek-chat');
    expect(result.current.defaults.defaultModel).toBe('deepseek/deepseek-chat');
  });

  it('merges a saved provider and refreshes choices', async () => {
    const client = fakeClient();
    const { result } = renderHook(() => useModelSettings(client));
    await waitFor(() => expect(result.current.providers).toHaveLength(1));

    await act(async () => {
      await result.current.saveProvider({
        id: 'deepseek',
        name: 'DeepSeek 2',
        api: 'anthropic',
        baseUrl: 'https://api.deepseek.com/anthropic',
        apiKey: '',
        enabled: true,
        models: [],
      });
    });
    expect(result.current.providers[0]?.name).toBe('DeepSeek 2');
  });

  it('rolls back defaults when saving fails', async () => {
    const client = fakeClient({
      saveModelDefaults: async () => {
        throw new Error('保存失败');
      },
    });
    const { result } = renderHook(() => useModelSettings(client));
    await waitFor(() => expect(result.current.loading).toBe(false));

    let saved = true;
    await act(async () => {
      saved = await result.current.saveDefaults({
        defaultModel: 'other/model',
        fastModel: '',
      });
    });
    expect(saved).toBe(false);
    expect(result.current.defaults.defaultModel).toBe('deepseek/deepseek-chat');
    expect(result.current.error).toBe('保存失败');
  });
});
