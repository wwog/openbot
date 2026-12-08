// useBotThread 的测试：线程登记、历史加载、乐观发送与失败回滚、缺口重拉、停止。
// fake client 只捕获 subscribeBotThread 回调，不发起真实 SSE；投影细节在 botProjection 单测覆盖。

import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type {
  BotStreamEvent,
  BotThreadWire,
  ConversationMessageWire,
} from '../protocol/workspace';
import { WorkspaceApiError } from '../protocol/workspace';
import { useBotThread, type BotThreadClient } from './useBotThread';

const THREAD: BotThreadWire = { id: 'ui_bot1', status: 'active' };

function historyMessage(
  seq: number,
  role: 'user' | 'bot',
  text: string,
): ConversationMessageWire {
  return { seq, conversation: THREAD.id, role, text, at_ms: seq };
}

interface Fake {
  client: BotThreadClient;
  emit: (event: BotStreamEvent) => void;
  listMessages: ReturnType<typeof vi.fn>;
  sendBotMessage: ReturnType<typeof vi.fn>;
  stopBotTurn: ReturnType<typeof vi.fn>;
}

function fakeClient(overrides: Partial<BotThreadClient> = {}): Fake {
  let listener: ((event: BotStreamEvent) => void) | null = null;
  const listMessages = vi.fn(async () => [historyMessage(1, 'bot', '历史回复')]);
  const sendBotMessage = vi.fn(async () => undefined);
  const stopBotTurn = vi.fn(async () => undefined);
  const base: BotThreadClient = {
    ensureBotThread: async () => THREAD,
    listBotThreadMessages: listMessages,
    sendBotMessage,
    stopBotTurn,
    subscribeBotThread: (_botId, _threadId, onEvent) => {
      listener = onEvent;
      return () => {
        listener = null;
      };
    },
  };
  return {
    client: Object.assign(base, overrides),
    emit: (event) => listener?.(event),
    listMessages,
    sendBotMessage,
    stopBotTurn,
  };
}

describe('useBotThread', () => {
  it('loads history through the server issued thread id', async () => {
    const fake = fakeClient();
    const { result } = renderHook(() => useBotThread(fake.client, 'bot1'));

    await waitFor(() => expect(result.current.threadId).toBe('ui_bot1'));
    expect(fake.listMessages).toHaveBeenCalledWith('bot1', 'ui_bot1', 50);
    await waitFor(() =>
      expect(result.current.messages.map((message) => message.content)).toEqual(['历史回复']),
    );
    expect(result.current.connected).toBe(true);
  });

  it('sends optimistically and confirms the message on accept', async () => {
    const fake = fakeClient();
    const { result } = renderHook(() => useBotThread(fake.client, 'bot1'));
    await waitFor(() => expect(result.current.threadId).toBe('ui_bot1'));

    await act(async () => {
      expect(await result.current.send('帮我看看')).toBe(true);
    });

    const clientMsgId = fake.sendBotMessage.mock.calls[0][3] as string;
    expect(fake.sendBotMessage).toHaveBeenCalledWith('bot1', 'ui_bot1', '帮我看看', clientMsgId);
    expect(
      result.current.messages.find((message) => message.role === 'user')?.status,
    ).toBe('sending');

    act(() => {
      fake.emit({
        kind: 'profile',
        event: {
          type: 'accepted',
          bot_id: 'bot1',
          thread_id: 'ui_bot1',
          turn_id: 't1',
          client_msg_id: clientMsgId,
          queue_position: 1,
        },
      });
    });

    expect(
      result.current.messages.find((message) => message.role === 'user')?.status,
    ).toBe('sent');
    expect(result.current.busy).toBe(true);
  });

  it('rolls back the optimistic message and surfaces the gateway next step', async () => {
    const fake = fakeClient({
      sendBotMessage: async () => {
        throw new WorkspaceApiError({
          status: 429,
          code: 'bot_queue_full',
          message: 'Bot 队列已满（上限 4）',
          next: '等待当前 turn 完成或停止后重试',
          retryable: true,
        });
      },
    });
    const { result } = renderHook(() => useBotThread(fake.client, 'bot1'));
    await waitFor(() => expect(result.current.threadId).toBe('ui_bot1'));

    await act(async () => {
      expect(await result.current.send('再来一条')).toBe(false);
    });

    expect(result.current.messages.some((message) => message.content === '再来一条')).toBe(
      false,
    );
    expect(result.current.error).toContain('等待当前 turn 完成或停止后重试');
    expect(result.current.composerDisabled).toBe(false);
  });

  it('disables the composer when the thread is closed', async () => {
    const fake = fakeClient({
      ensureBotThread: async () => ({ id: 'ui_bot1', status: 'closed' }),
    });
    const { result } = renderHook(() => useBotThread(fake.client, 'bot1'));

    await waitFor(() => expect(result.current.composerDisabled).toBe(true));
  });

  it('refetches history and drops stale turns on lagged', async () => {
    const fake = fakeClient();
    const { result } = renderHook(() => useBotThread(fake.client, 'bot1'));
    await waitFor(() => expect(result.current.threadId).toBe('ui_bot1'));

    act(() => {
      fake.emit({
        kind: 'profile',
        event: {
          type: 'tool_call',
          bot_id: 'bot1',
          thread_id: 'ui_bot1',
          turn_id: 't1',
          name: 'session_search',
          arguments: { query: 'x' },
        },
      });
    });
    expect(result.current.messages.some((message) => message.toolCalls?.length)).toBe(true);

    act(() => {
      fake.emit({ kind: 'lagged', skipped: 3 });
    });

    await waitFor(() => expect(fake.listMessages).toHaveBeenCalledTimes(2));
    await waitFor(() =>
      expect(result.current.messages.map((message) => message.content)).toEqual(['历史回复']),
    );
    expect(result.current.messages.some((message) => message.toolCalls?.length)).toBe(false);
  });

  it('refetches history after the stream reconnects', async () => {
    const fake = fakeClient();
    const { result } = renderHook(() => useBotThread(fake.client, 'bot1'));
    await waitFor(() => expect(result.current.threadId).toBe('ui_bot1'));

    act(() => {
      fake.emit({ kind: 'error' });
    });
    expect(result.current.connected).toBe(false);

    act(() => {
      fake.emit({ kind: 'open' });
    });

    await waitFor(() => expect(fake.listMessages).toHaveBeenCalledTimes(2));
    expect(result.current.connected).toBe(true);
  });

  it('stops the running turn through the thread stop endpoint', async () => {
    const fake = fakeClient();
    const { result } = renderHook(() => useBotThread(fake.client, 'bot1'));
    await waitFor(() => expect(result.current.threadId).toBe('ui_bot1'));

    await act(async () => {
      await result.current.stop();
    });

    expect(fake.stopBotTurn).toHaveBeenCalledWith('bot1', 'ui_bot1');
  });
});
