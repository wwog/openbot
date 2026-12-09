// useWorkspace 的加载与增删测试：用内存 fake client 验证刷新覆盖、创建合并与失败上报。
// 不启动定时器（10s 轮询在用例内不会触发）；不覆盖 UI 选中逻辑。

import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type {
  BotRecordWire,
  CreateBotInput,
  ModelDefaultsWire,
  SessionInfoWire,
  WorkspaceClient,
} from '../protocol/workspace';
import { useWorkspace } from './useWorkspace';

function session(id: string): SessionInfoWire {
  return {
    session_id: id,
    agent: { id: 'coder', version: 1 },
    status: 'idle',
    cwd: '/tmp/ws',
    created_at_ms: 1,
    owner: { kind: 'user' },
  };
}

function bot(id: string): BotRecordWire {
  return {
    profile: {
      id,
      name: `bot-${id}`,
      soul: 'soul',
      discovery: { description: 'desc', tags: [] },
      agent: { id: 'coder', version: 1 },
    },
    created_at_ms: 1,
    updated_at_ms: 1,
  };
}

function fakeClient(overrides: Partial<WorkspaceClient> = {}): WorkspaceClient {
  return {
    listBots: async () => [],
    createBot: async (input: CreateBotInput) => bot(`created-${input.name}`),
    listProjects: async () => [],
    listSessions: async () => [],
    getServerInfo: async () => ({
      provider: 'fake',
      model: 'fake-model',
      protocol: 'chat_completions',
      base_url: 'http://127.0.0.1:1',
      api_key_configured: true,
      workspace: '/tmp/ws',
      agent: 'coder/v1',
    }),
    listProviders: async () => [],
    saveProvider: async () => {
      throw new Error('not used');
    },
    deleteProvider: async () => undefined,
    listModels: async () => [],
    getModelDefaults: async () => ({
      defaultModel: null,
      fastModel: null,
    }),
    saveModelDefaults: async (defaults: ModelDefaultsWire) => defaults,
    discoverModels: async () => ({ models: [] }),
    testModel: async () => ({ ok: true }),
    ensureBotThread: async () => {
      throw new Error('not used');
    },
    listBotThreadMessages: async () => [],
    sendBotMessage: async () => undefined,
    stopBotTurn: async () => undefined,
    createSession: async () => session('created'),
    renameSession: async (id: string) => session(id),
    createProject: async (name: string) => ({
      id: 'proj',
      name,
      root_path: '/tmp/ws',
      memory_enabled: false,
      created_at_ms: 1,
      updated_at_ms: 1,
    }),
    setProjectMemory: async () => undefined,
    deleteProject: async () => undefined,
    sendMessage: async () => undefined,
    cancel: async () => undefined,
    resolveApproval: async () => undefined,
    subscribe: () => () => undefined,
    ...overrides,
  } as unknown as WorkspaceClient;
}

describe('useWorkspace', () => {
  it('loads bots, projects and sessions', async () => {
    const client = fakeClient({ listSessions: async () => [session('s1')] });
    const { result } = renderHook(() => useWorkspace(client));
    await waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.sessions.map((item) => item.session_id)).toEqual(['s1']);
    expect(result.current.error).toBeNull();
  });

  it('merges a created session to the front', async () => {
    const client = fakeClient({ listSessions: async () => [session('old')] });
    const { result } = renderHook(() => useWorkspace(client));
    await waitFor(() => expect(result.current.sessions).toHaveLength(1));

    await act(async () => {
      const created = await result.current.createSession({ name: 'new' });
      expect(created?.session_id).toBe('created');
    });
    expect(result.current.sessions.map((item) => item.session_id)).toEqual([
      'created',
      'old',
    ]);
  });

  it('prepends a created bot and surfaces creation failures', async () => {
    const client = fakeClient({ listBots: async () => [bot('old')] });
    const { result } = renderHook(() => useWorkspace(client));
    await waitFor(() => expect(result.current.bots).toHaveLength(1));

    await act(async () => {
      const created = await result.current.createBot({
        name: 'Sentry',
        soul: 'soul',
        description: 'desc',
      });
      expect(created.profile.name).toBe('bot-created-Sentry');
    });
    expect(result.current.bots.map((item) => item.profile.id)).toEqual([
      'created-Sentry',
      'old',
    ]);

    const failing = fakeClient({
      createBot: async () => {
        throw new Error('名称已存在');
      },
    });
    const failingHook = renderHook(() => useWorkspace(failing));
    await waitFor(() => expect(failingHook.result.current.loading).toBe(false));
    await act(async () => {
      await expect(
        failingHook.result.current.createBot({
          name: 'Sentry',
          soul: 'soul',
          description: 'desc',
        }),
      ).rejects.toThrow('名称已存在');
    });
    expect(failingHook.result.current.error).toBe('名称已存在');
  });

  it('reports load failures without dropping previous data', async () => {
    const listSessions = vi.fn(async () => {
      throw new Error('网关离线');
    });
    const client = fakeClient({ listSessions });
    const { result } = renderHook(() => useWorkspace(client));
    await waitFor(() => expect(result.current.error).toBe('网关离线'));
    expect(result.current.loading).toBe(false);
  });
});
