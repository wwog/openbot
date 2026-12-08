// 事件投影的单测：只覆盖协议 → MessageView 的折叠规则。
// 用最小信封构造事件，不启动网络；失败时应能直接定位到某个 event 名。

import { describe, expect, it } from 'vitest';
import type { DurableEnvelope } from '../protocol/workspace';
import { projectTimeline, type TimelineItem } from './projection';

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

describe('projectTimeline', () => {
  it('replaces streaming deltas with the authoritative assistant step', () => {
    const items: TimelineItem[] = [
      { kind: 'local', clientMsgId: 'c1', text: 'hi', ts: 0 },
      {
        kind: 'durable',
        envelope: envelope(
          1,
          'user_input',
          { client_msg_id: 'c1', parts: [{ type: 'text', content: 'hi' }] },
          null,
        ),
      },
      { kind: 'durable', envelope: envelope(2, 'turn_started', {}) },
      {
        kind: 'ephemeral',
        event: { type: 'text_delta', turn_id: 'turn_1', text: 'He' },
      },
    ];
    const first = projectTimeline(items);
    // 乐观消息被同 client_msg_id 的 durable 消息替换，只剩一条用户消息。
    expect(first.messages.filter((message) => message.role === 'user')).toHaveLength(1);
    expect(first.messages.at(-1)?.content).toBe('He');
    expect(first.busy).toBe(true);

    const completed = projectTimeline([
      ...items,
      {
        kind: 'durable',
        envelope: envelope(3, 'assistant_step', {
          step: 0,
          response: {
            items: [{ type: 'assistant', content: 'Hello', tool_calls: [] }],
          },
        }),
      },
      {
        kind: 'durable',
        envelope: envelope(4, 'turn_completed', {
          stop: 'end_turn',
          usage: {},
          final_text: 'Hello',
        }),
      },
    ]);
    const assistant = completed.messages.at(-1);
    expect(assistant?.content).toBe('Hello');
    expect(assistant?.status).toBe('sent');
    expect(completed.busy).toBe(false);
  });

  it('fills the tool part from tool_result', () => {
    const items: TimelineItem[] = [
      {
        kind: 'durable',
        envelope: envelope(1, 'assistant_step', {
          step: 0,
          response: {
            items: [
              {
                type: 'assistant',
                content: '',
                tool_calls: [{ id: 'call_1', name: 'exec_command', arguments: '{}' }],
              },
            ],
          },
        }),
      },
      {
        kind: 'durable',
        envelope: envelope(2, 'tool_call_requested', {
          call_id: 'call_1',
          name: 'exec_command',
          arguments: '{"cmd":"ls"}',
          risk: 'low',
          requires_approval: false,
        }),
      },
      {
        kind: 'durable',
        envelope: envelope(3, 'tool_result', {
          call_id: 'call_1',
          name: 'exec_command',
          parts: [{ type: 'text', content: 'ok' }],
          is_error: false,
          duration_ms: 12,
          truncated: false,
        }),
      },
    ];
    const projected = projectTimeline(items);
    const toolPart = projected.messages
      .flatMap((message) => message.parts ?? [])
      .find((part) => part.kind === 'tool');
    expect(toolPart?.kind).toBe('tool');
    if (toolPart?.kind === 'tool') {
      expect(toolPart.call.status).toBe('success');
      expect(toolPart.call.output).toBe('ok');
      expect(toolPart.call.kind).toBe('shell');
      expect(toolPart.call.durationMs).toBe(12);
    }
  });

  it('attaches and clears approvals', () => {
    const requested = projectTimeline([
      {
        kind: 'durable',
        envelope: envelope(1, 'approval_requested', {
          approval_id: 'appr_1',
          call_id: 'call_1',
          tool_name: 'exec_command',
          summary: '运行 ls',
          risk: 'medium',
          deadline_ms: 1000,
        }),
      },
    ]);
    expect(requested.messages.at(-1)?.approval?.id).toBe('appr_1');

    const resolved = projectTimeline([
      {
        kind: 'durable',
        envelope: envelope(1, 'approval_requested', {
          approval_id: 'appr_1',
          call_id: 'call_1',
          tool_name: 'exec_command',
          summary: '运行 ls',
          risk: 'medium',
          deadline_ms: 1000,
        }),
      },
      {
        kind: 'durable',
        envelope: envelope(2, 'approval_resolved', {
          approval_id: 'appr_1',
          decision: 'approve',
        }),
      },
    ]);
    expect(resolved.messages.at(-1)?.approval).toBeNull();
  });

  it('marks a failed turn as error', () => {
    const projected = projectTimeline([
      { kind: 'durable', envelope: envelope(1, 'turn_started', {}) },
      {
        kind: 'durable',
        envelope: envelope(2, 'turn_failed', {
          error: { kind: 'model', message: '连接超时' },
          usage: {},
        }),
      },
    ]);
    expect(projected.messages.at(-1)?.status).toBe('error');
    expect(projected.messages.at(-1)?.error).toBe('连接超时');
    expect(projected.busy).toBe(false);
  });
});
