// botProjection 的测试：history 与实时 turn 的合并、工具卡合并、终态与忙碌态。
// 纯函数，不订阅；订阅与重拉在 useBotThread 测试里覆盖。

import { describe, expect, it } from 'vitest';
import type { ConversationMessageWire } from '../protocol/workspace';
import {
  dropBotLocal,
  projectBotThread,
  type BotPendingItem,
} from './botProjection';

function historyMessage(
  seq: number,
  role: 'user' | 'bot',
  text: string,
): ConversationMessageWire {
  return { seq, conversation: 'ui_bot1', role, text, at_ms: seq };
}

function turn(
  turnId: string,
  overrides: Partial<Extract<BotPendingItem, { kind: 'turn' }>> = {},
): Extract<BotPendingItem, { kind: 'turn' }> {
  return {
    kind: 'turn',
    turnId,
    startedAt: 10,
    step: 0,
    tools: [],
    cards: [],
    status: 'streaming',
    ...overrides,
  };
}

describe('projectBotThread', () => {
  it('projects history into user and assistant messages', () => {
    const { messages, busy } = projectBotThread(
      [historyMessage(1, 'user', '你好'), historyMessage(2, 'bot', '在')],
      [],
    );

    expect(messages.map((message) => [message.role, message.content])).toEqual([
      ['user', '你好'],
      ['assistant', '在'],
    ]);
    expect(messages.every((message) => message.status === 'sent')).toBe(true);
    expect(busy).toBe(false);
  });

  it('keeps the optimistic user message before its turn and marks it sent on accept', () => {
    const { messages } = projectBotThread(
      [],
      [
        { kind: 'local', clientMsgId: 'c1', text: '帮我看看', ts: 1, sent: true },
        turn('t1', { text: '好的', status: 'sent' }),
      ],
    );

    expect(messages.map((message) => message.role)).toEqual(['user', 'assistant']);
    expect(messages[0].status).toBe('sent');
    expect(messages[1].content).toBe('好的');
  });

  it('marks an unconfirmed local message as sending', () => {
    const { messages } = projectBotThread(
      [],
      [{ kind: 'local', clientMsgId: 'c1', text: '在吗', ts: 1, sent: false }],
    );

    expect(messages).toHaveLength(1);
    expect(messages[0].status).toBe('sending');
  });

  it('reports busy while a turn has no terminal state', () => {
    expect(projectBotThread([], [turn('t1')]).busy).toBe(true);
    expect(projectBotThread([], [turn('t1', { status: 'sent' })]).busy).toBe(false);
    expect(projectBotThread([], [turn('t1', { status: 'error' })]).busy).toBe(false);
  });

  it('exposes tool calls both as parts and as toolCalls so the list renders cards', () => {
    const { messages } = projectBotThread(
      [],
      [
        turn('t1', {
          tools: [
            {
              id: 'tool:t1:session_search#0',
              name: 'session_search',
              kind: 'search',
              status: 'success',
              output: '命中 2 条',
            },
          ],
          text: '查完了',
          status: 'sent',
        }),
      ],
    );

    const message = messages[0];
    expect(message.toolCalls).toHaveLength(1);
    expect(message.toolCalls?.[0].id).toBe('tool:t1:session_search#0');
    expect(message.parts?.some((part) => part.kind === 'tool')).toBe(true);
  });

  it('carries dispatch cards for derived sessions', () => {
    const { messages } = projectBotThread(
      [],
      [
        turn('t1', {
          cards: [{ kind: 'dispatch', sessionId: 's9', status: 'running' }],
          status: 'sent',
        }),
      ],
    );

    expect(messages[0].botCards).toEqual([
      { kind: 'dispatch', sessionId: 's9', status: 'running' },
    ]);
  });

  it('surfaces a failed turn as an error message', () => {
    const { messages, busy } = projectBotThread(
      [],
      [turn('t1', { status: 'error', error: '模型不可用' })],
    );

    expect(messages[0].status).toBe('error');
    expect(messages[0].error).toBe('模型不可用');
    expect(busy).toBe(false);
  });
});

describe('dropBotLocal', () => {
  it('removes only the rolled back optimistic message', () => {
    const pending: BotPendingItem[] = [
      { kind: 'local', clientMsgId: 'c1', text: 'a', ts: 1, sent: false },
      { kind: 'local', clientMsgId: 'c2', text: 'b', ts: 2, sent: false },
      turn('t1'),
    ];

    const next = dropBotLocal(pending, 'c1');

    expect(next).toHaveLength(2);
    expect(next.some((item) => item.kind === 'local' && item.clientMsgId === 'c1')).toBe(
      false,
    );
  });
});
