// useSessionStream 的测试：订阅回调、消息投影、乐观发送与失败回滚。
// fake client 只捕获 subscribe 回调，不发起真实 SSE；序号去重与投影细节由 projection 单测覆盖。

import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type {
  DurableEnvelope,
  ModelDefaultsWire,
  StreamEvent,
  WorkspaceClient,
} from '../protocol/workspace';
import { useSessionStream } from './useSessionStream';

function envelope(
  seq: number,
  event: string,
  data: Record<string, unknown>,
  turnId: string | null = 'turn_1',
): DurableEnvelope {
  return {
    session_id: 's1',
    seq,
    turn_id: turnId,
    ts_ms: seq,
    kind: event,
    payload: { event, data },
  };
}

function fakeClient(overrides: Partial<WorkspaceClient> = {}): WorkspaceClient {
  return {
    listBots: async () => [],
    listProjects: async () => [],
    listSessions: async () => [],
    getServerInfo: async () => {
      throw new Error('not used');
    },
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
    createSession: async () => {
      throw new Error('not used');
    },
    renameSession: async () => {
      throw new Error('not used');
    },
    createProject: async () => {
      throw new Error('not used');
    },
    setProjectMemory: async () => {
      throw new Error('not used');
    },
    deleteProject: async () => undefined,
    sendMessage: async () => undefined,
    cancel: async () => undefined,
    resolveApproval: async () => undefined,
    subscribe: () => () => undefined,
    ...overrides,
  } as unknown as WorkspaceClient;
}

describe('useSessionStream', () => {
  it('projects durable events into messages', () => {
    let emit: ((event: StreamEvent) => void) | null = null;
    const client = fakeClient({
      subscribe: (_sessionId, onEvent) => {
        emit = onEvent;
        return () => {
          emit = null;
        };
      },
    });
    const { result } = renderHook(() => useSessionStream(client, 's1'));
    expect(emit).not.toBeNull();

    act(() => {
      emit?.({ kind: 'durable', envelope: envelope(1, 'turn_started', {}) });
      emit?.({
        kind: 'durable',
        envelope: envelope(2, 'assistant_step', {
          step: 0,
          response: {
            items: [{ type: 'assistant', content: 'Hello', tool_calls: [] }],
          },
        }),
      });
      emit?.({
        kind: 'durable',
        envelope: envelope(3, 'turn_completed', {
          stop: 'end_turn',
          final_text: 'Hello',
        }),
      });
    });

    expect(result.current.messages.at(-1)?.content).toBe('Hello');
    expect(result.current.messages.at(-1)?.status).toBe('sent');
    expect(result.current.busy).toBe(false);
  });

  it('removes the optimistic message when the durable user_input arrives', async () => {
    let emit: ((event: StreamEvent) => void) | null = null;
    let clientMsgId = '';
    const client = fakeClient({
      sendMessage: async (_sessionId, _text, id) => {
        clientMsgId = id;
      },
      subscribe: (_sessionId, onEvent) => {
        emit = onEvent;
        return () => {
          emit = null;
        };
      },
    });
    const { result } = renderHook(() => useSessionStream(client, 's1'));

    await act(async () => {
      const ok = await result.current.send('hi');
      expect(ok).toBe(true);
    });
    expect(result.current.messages.filter((message) => message.role === 'user')).toHaveLength(1);

    act(() => {
      emit?.({
        kind: 'durable',
        envelope: envelope(
          1,
          'user_input',
          { client_msg_id: clientMsgId, parts: [{ type: 'text', content: 'hi' }] },
          null,
        ),
      });
    });
    expect(result.current.messages.filter((message) => message.role === 'user')).toHaveLength(1);
    expect(result.current.messages.at(-1)?.status).toBe('sent');
  });

  it('forwards the user answer with an approval decision', async () => {
    const resolveApproval = vi.fn(async () => undefined);
    const client = fakeClient({ resolveApproval });
    const { result } = renderHook(() => useSessionStream(client, 's1'));

    await act(async () => {
      await result.current.approve('appr_1', 'approve', 'use the staging key');
    });

    expect(resolveApproval).toHaveBeenCalledWith(
      's1',
      'appr_1',
      'approve',
      'use the staging key',
    );
  });

  it('rolls back the optimistic message when sending fails', async () => {
    const client = fakeClient({
      sendMessage: async () => {
        throw new Error('网关拒绝');
      },
    });
    const { result } = renderHook(() => useSessionStream(client, 's1'));

    await act(async () => {
      const ok = await result.current.send('hi');
      expect(ok).toBe(false);
    });
    expect(result.current.messages).toHaveLength(0);
    expect(result.current.error).toBe('网关拒绝');
  });
});
