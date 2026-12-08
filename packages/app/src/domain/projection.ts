// 事件投影：把网关的 durable / ephemeral 事件与本地乐观消息折叠成 Codroid
// 的 MessageView 列表。纯函数，不做 IO、不依赖 React，便于单独测试。
// 不负责连接生命周期；订阅与去重在 useSessionStream 中完成。

import type {
  AgentMessagePartView,
  AgentMessageView,
  AgentToolCallView,
  AgentToolCallView as ToolCall,
} from '@openbot/ui';
import type {
  DurableEnvelope,
  EphemeralWire,
  SessionStatusWire,
} from '../protocol/workspace';

export type TimelineItem =
  | { kind: 'durable'; envelope: DurableEnvelope }
  | { kind: 'ephemeral'; event: EphemeralWire }
  | { kind: 'local'; clientMsgId: string; text: string; ts: number };

export interface ProjectedTimeline {
  messages: AgentMessageView[];
  /** 服务端仍有进行中的 turn；用于输入框的停止态与忙碌态。 */
  busy: boolean;
}

interface TurnAcc {
  turnId: string;
  message: AgentMessageView;
  parts: AgentMessagePartView[];
  /** 工具 call id → parts 下标；同一工具被多次事件更新时只保留一段。 */
  tools: Map<string, number>;
  pendingText: string;
  pendingReasoning: string;
}

const TERMINAL_STATES = new Set([
  'completed',
  'incomplete',
  'cancelled',
  'interrupted',
  'failed',
]);

function textOfPart(part: unknown): string {
  if (!part || typeof part !== 'object') return '';
  const record = part as Record<string, unknown>;
  if (record.type === 'text' && typeof record.content === 'string') {
    return record.content;
  }
  if (record.type === 'image') return '[图片]';
  return '';
}

function joinParts(parts: unknown): string {
  if (!Array.isArray(parts)) return '';
  return parts.map(textOfPart).filter(Boolean).join('\n');
}

function stringValue(value: unknown): string | undefined {
  return typeof value === 'string' ? value : undefined;
}

function numberValue(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) ? value : undefined;
}

/** 工具名 → 消息流里的图标分组；未知工具归到 other。Bot 投影复用同一套归类。 */
export function toolKind(name: string): ToolCall['kind'] {
  const lower = name.toLowerCase();
  if (/apply_patch|write|edit|create|delete|move/.test(lower)) return 'write';
  if (/read|list|cat|glob|view/.test(lower)) return 'read';
  if (/grep|search|find/.test(lower)) return 'search';
  if (/exec|shell|command|bash|terminal|stdin/.test(lower)) return 'shell';
  if (/fetch|http|url|web|browser/.test(lower)) return 'network';
  return 'other';
}

function riskLevel(value: unknown): 'low' | 'medium' | 'high' | undefined {
  return value === 'low' || value === 'medium' || value === 'high' ? value : undefined;
}

/** 会话生命周期 → 侧栏/任务卡的 running 视觉。 */
export function sessionRunning(status: SessionStatusWire | undefined): boolean {
  return status === 'active';
}

export function projectTimeline(items: TimelineItem[]): ProjectedTimeline {
  const messages: AgentMessageView[] = [];
  const turns = new Map<string, TurnAcc>();
  const durableUserIds = new Set<string>();
  let busy = false;

  const createTurn = (turnId: string, ts: number): TurnAcc => {
    const existing = turns.get(turnId);
    if (existing) return existing;
    const message: AgentMessageView = {
      id: `assistant:${turnId}`,
      role: 'assistant',
      content: '',
      timestamp: ts,
      turnId,
      status: 'streaming',
      parts: [],
    };
    const acc: TurnAcc = {
      turnId,
      message,
      parts: [],
      tools: new Map(),
      pendingText: '',
      pendingReasoning: '',
    };
    turns.set(turnId, acc);
    messages.push(message);
    return acc;
  };

  const sync = (acc: TurnAcc) => {
    const parts = [...acc.parts];
    if (acc.pendingReasoning) {
      parts.push({
        kind: 'reasoning',
        id: `${acc.turnId}:pending:r`,
        text: acc.pendingReasoning,
        streaming: true,
      });
    }
    if (acc.pendingText) {
      parts.push({
        kind: 'content',
        id: `${acc.turnId}:pending:c`,
        text: acc.pendingText,
        streaming: true,
      });
    }
    const contentText = parts
      .filter((part): part is Extract<AgentMessagePartView, { kind: 'content' }> => part.kind === 'content')
      .map((part) => part.text)
      .join('');
    const reasoningText = parts
      .filter((part): part is Extract<AgentMessagePartView, { kind: 'reasoning' }> => part.kind === 'reasoning')
      .map((part) => part.text)
      .join('');
    acc.message.parts = parts;
    acc.message.content = contentText;
    acc.message.reasoning = reasoningText || undefined;
  };

  const upsertTool = (acc: TurnAcc, call: AgentToolCallView) => {
    const index = acc.tools.get(call.id);
    if (index !== undefined) {
      const part = acc.parts[index];
      if (part?.kind === 'tool') {
        part.call = { ...part.call, ...call };
      }
      return;
    }
    acc.tools.set(call.id, acc.parts.length);
    acc.parts.push({ kind: 'tool', id: `tool:${call.id}`, call });
  };

  const findTool = (acc: TurnAcc, callId: string): AgentToolCallView | null => {
    const index = acc.tools.get(callId);
    if (index === undefined) return null;
    const part = acc.parts[index];
    return part?.kind === 'tool' ? part.call : null;
  };

  for (const item of items) {
    if (item.kind === 'local') {
      messages.push({
        id: `local:${item.clientMsgId}`,
        role: 'user',
        content: item.text,
        timestamp: item.ts,
        status: 'sending',
      });
      continue;
    }

    if (item.kind === 'ephemeral') {
      const event = item.event;
      const turnId = event.turn_id;
      if (!turnId) continue;
      if (event.type === 'status') {
        busy = !TERMINAL_STATES.has(event.state ?? '');
        continue;
      }
      const acc = createTurn(turnId, Date.now());
      if (event.type === 'text_delta') {
        acc.pendingText += event.text ?? '';
        sync(acc);
      } else if (event.type === 'reasoning_delta') {
        acc.pendingReasoning += event.text ?? '';
        sync(acc);
      } else if (event.type === 'tool_progress' && event.call_id) {
        const call = findTool(acc, event.call_id);
        if (call) call.summary = event.message;
      } else if (event.type === 'model_retrying') {
        busy = true;
      }
      continue;
    }

    const envelope = item.envelope;
    const payload = envelope.payload;
    const data = payload.data ?? {};
    const ts = envelope.ts_ms;
    const turnId = envelope.turn_id ?? undefined;
    const eventName = payload.event || envelope.kind;

    switch (eventName) {
      case 'user_input': {
        const clientMsgId = stringValue(data.client_msg_id);
        if (clientMsgId) {
          if (durableUserIds.has(clientMsgId)) break;
          durableUserIds.add(clientMsgId);
        }
        messages.push({
          id: clientMsgId ? `user:${clientMsgId}` : `user:${envelope.seq}`,
          role: 'user',
          content: joinParts(data.parts),
          timestamp: ts,
          status: 'sent',
        });
        break;
      }
      case 'turn_started': {
        if (!turnId) break;
        const acc = createTurn(turnId, ts);
        acc.message.startedAt = ts;
        busy = true;
        break;
      }
      case 'turn_queued':
        busy = true;
        break;
      case 'assistant_step': {
        if (!turnId) break;
        const acc = createTurn(turnId, ts);
        // 这一步的全文到达后，增量缓冲被权威内容替换，避免重复。
        acc.pendingText = '';
        acc.pendingReasoning = '';
        const response = (data.response ?? {}) as Record<string, unknown>;
        const items = Array.isArray(response.items) ? response.items : [];
        const step = numberValue(data.step) ?? 0;
        items.forEach((raw, index) => {
          if (!raw || typeof raw !== 'object') return;
          const modelItem = raw as Record<string, unknown>;
          if (modelItem.type === 'reasoning') {
            const text = stringValue(modelItem.text);
            if (text) {
              acc.parts.push({
                kind: 'reasoning',
                id: `${turnId}:r:${step}:${index}`,
                text,
              });
            }
            return;
          }
          if (modelItem.type !== 'assistant') return;
          const content = stringValue(modelItem.content);
          if (content) {
            acc.parts.push({
              kind: 'content',
              id: `${turnId}:c:${step}:${index}`,
              text: content,
            });
          }
          const toolCalls = Array.isArray(modelItem.tool_calls) ? modelItem.tool_calls : [];
          toolCalls.forEach((rawCall) => {
            if (!rawCall || typeof rawCall !== 'object') return;
            const call = rawCall as Record<string, unknown>;
            const id = stringValue(call.id);
            const name = stringValue(call.name);
            if (!id || !name) return;
            upsertTool(acc, {
              id,
              name,
              kind: toolKind(name),
              status: 'pending',
              title: name,
              input: stringValue(call.arguments),
            });
          });
        });
        sync(acc);
        break;
      }
      case 'tool_call_requested': {
        if (!turnId) break;
        const callId = stringValue(data.call_id);
        const name = stringValue(data.name);
        if (!callId || !name) break;
        const acc = createTurn(turnId, ts);
        upsertTool(acc, {
          id: callId,
          name,
          kind: toolKind(name),
          status: 'running',
          title: name,
          input: stringValue(data.arguments),
        });
        sync(acc);
        break;
      }
      case 'tool_result': {
        if (!turnId) break;
        const callId = stringValue(data.call_id);
        if (!callId) break;
        const acc = createTurn(turnId, ts);
        const isError = data.is_error === true;
        const result = {
          status: (isError ? 'error' : 'success') as 'error' | 'success',
          output: joinParts(data.parts),
          durationMs: numberValue(data.duration_ms),
        };
        const existing = findTool(acc, callId);
        if (existing) {
          Object.assign(existing, result);
        } else {
          const name = stringValue(data.name) ?? callId;
          upsertTool(acc, {
            id: callId,
            name,
            kind: toolKind(name),
            title: name,
            ...result,
          });
        }
        sync(acc);
        break;
      }
      case 'approval_requested': {
        if (!turnId) break;
        const acc = createTurn(turnId, ts);
        acc.message.approval = {
          id: stringValue(data.approval_id) ?? `approval:${envelope.seq}`,
          sessionId: envelope.session_id,
          title: stringValue(data.tool_name) ?? '工具调用需要授权',
          description: stringValue(data.summary),
          toolName: stringValue(data.tool_name),
          risk: riskLevel(data.risk),
          options: ['once', 'deny'],
          requestedAt: ts,
        };
        break;
      }
      case 'approval_resolved': {
        if (!turnId) break;
        const acc = createTurn(turnId, ts);
        acc.message.approval = null;
        break;
      }
      case 'turn_completed': {
        if (!turnId) break;
        const acc = createTurn(turnId, ts);
        const finalText = stringValue(data.final_text);
        if (finalText && !acc.message.content) {
          acc.parts.push({
            kind: 'content',
            id: `${turnId}:final`,
            text: finalText,
          });
        }
        sync(acc);
        acc.message.status = 'sent';
        acc.message.completedAt = ts;
        busy = false;
        break;
      }
      case 'turn_failed': {
        if (!turnId) break;
        const acc = createTurn(turnId, ts);
        const error = (data.error ?? {}) as Record<string, unknown>;
        acc.message.status = 'error';
        acc.message.error = stringValue(error.message) ?? '本轮执行失败';
        acc.message.completedAt = ts;
        busy = false;
        break;
      }
      case 'turn_cancelled':
      case 'turn_interrupted':
      case 'turn_incomplete': {
        if (!turnId) break;
        const acc = createTurn(turnId, ts);
        sync(acc);
        acc.message.status = 'sent';
        acc.message.completedAt = ts;
        busy = false;
        break;
      }
      default:
        break;
    }
  }

  // durable user_input 到达后撤掉同 client_msg_id 的乐观消息，避免两条。
  const visible = messages.filter(
    (message) =>
      !(
        message.id.startsWith('local:') &&
        durableUserIds.has(message.id.slice('local:'.length))
      ),
  );

  // 已确认的 user_input 不应再显示 sending。
  for (const message of visible) {
    if (message.role === 'user' && message.id.startsWith('user:')) {
      message.status = 'sent';
    }
  }

  return { messages: visible, busy };
}

/** 本地发送失败时撤回乐观消息；返回新时间线。 */
export function dropLocal(items: TimelineItem[], clientMsgId: string): TimelineItem[] {
  return items.filter(
    (item) => !(item.kind === 'local' && item.clientMsgId === clientMsgId),
  );
}
