// BotThread 投影：把读模型历史与实时 BotTurn 事件折叠成 Codroid 的 MessageView 列表。
// 纯函数，不做 IO、不依赖 React；线程登记、订阅与重拉在 useBotThread 中完成。
// 不负责 session 事件流（那是 domain/projection.ts）。

import type {
  AgentMessagePartView,
  AgentMessageView,
  AgentToolCallView,
} from '@openbot/ui';
import type {
  ConversationMessageWire,
  ProfileBotEventWire,
} from '../protocol/workspace';
import { toolKind } from './projection';

/** 尚未落进读模型的消息：乐观用户消息与进行中的 BotTurn。 */
export type BotPendingItem =
  | { kind: 'local'; clientMsgId: string; text: string; ts: number; sent: boolean }
  | {
      kind: 'turn';
      turnId: string;
      startedAt: number;
      /** 模型第几步；用于输入区的「正在思考」文案。 */
      step: number;
      tools: AgentToolCallView[];
      cards: NonNullable<AgentMessageView['botCards']>;
      status: 'streaming' | 'sent' | 'error';
      text?: string;
      error?: string;
    };

export interface ProjectedBotThread {
  messages: AgentMessageView[];
  /** 仍有未终态的 BotTurn；用于输入框的停止态与忙碌态。 */
  busy: boolean;
}

/** 工具卡 id：turn 内同名调用的序号保证 tool_call 与 tool_result 落同一张卡。 */
function toolId(turnId: string, name: string, index: number): string {
  return `tool:${turnId}:${name}#${index}`;
}

function toHistoryMessage(message: ConversationMessageWire): AgentMessageView {
  return {
    id: `hist:${message.seq}`,
    role: message.role === 'user' ? 'user' : 'assistant',
    content: message.text,
    timestamp: message.at_ms,
    status: 'sent',
  };
}

function toTurnMessage(item: Extract<BotPendingItem, { kind: 'turn' }>): AgentMessageView {
  // parts 与 toolCalls 都要写：MessageList 只从 toolCalls 渲染工具卡，
  // 而流式片段的顺序信息在 parts 里。
  const parts: AgentMessagePartView[] = item.tools.map((call) => ({
    kind: 'tool',
    id: `part:${call.id}`,
    call,
  }));
  if (item.text) {
    parts.push({ kind: 'content', id: `${item.turnId}:reply`, text: item.text });
  }
  return {
    id: `bot:${item.turnId}`,
    role: 'assistant',
    content: item.text ?? '',
    timestamp: item.startedAt,
    turnId: item.turnId,
    status: item.status,
    parts,
    toolCalls: item.tools.length > 0 ? item.tools : undefined,
    botCards: item.cards.length > 0 ? item.cards : undefined,
    error: item.error,
    startedAt: item.startedAt,
  };
}

export function projectBotThread(
  history: ConversationMessageWire[],
  pending: BotPendingItem[],
): ProjectedBotThread {
  const messages = history.map(toHistoryMessage);
  let busy = false;
  for (const item of pending) {
    if (item.kind === 'local') {
      messages.push({
        id: `local:${item.clientMsgId}`,
        role: 'user',
        content: item.text,
        timestamp: item.ts,
        status: item.sent ? 'sent' : 'sending',
      });
      continue;
    }
    if (item.status === 'streaming') busy = true;
    messages.push(toTurnMessage(item));
  }
  return { messages, busy };
}

/** 本地发送失败时撤回乐观消息；返回新时间线。 */
export function dropBotLocal(
  pending: BotPendingItem[],
  clientMsgId: string,
): BotPendingItem[] {
  return pending.filter(
    (item) => !(item.kind === 'local' && item.clientMsgId === clientMsgId),
  );
}

function upsertTurn(
  pending: BotPendingItem[],
  turnId: string,
  now: number,
): { next: BotPendingItem[]; turn: Extract<BotPendingItem, { kind: 'turn' }> } {
  const existing = pending.find(
    (item): item is Extract<BotPendingItem, { kind: 'turn' }> =>
      item.kind === 'turn' && item.turnId === turnId,
  );
  if (existing) return { next: pending, turn: existing };
  const turn: Extract<BotPendingItem, { kind: 'turn' }> = {
    kind: 'turn',
    turnId,
    startedAt: now,
    step: 0,
    tools: [],
    cards: [],
    status: 'streaming',
  };
  return { next: [...pending, turn], turn };
}

function replaceTurn(
  pending: BotPendingItem[],
  turn: Extract<BotPendingItem, { kind: 'turn' }>,
): BotPendingItem[] {
  return pending.map((item) =>
    item.kind === 'turn' && item.turnId === turn.turnId ? turn : item,
  );
}

/**
 * 折叠一条实时 BotTurn 事件；返回新时间线。
 *
 * `reply` / `stopped` / `failed` / `parent_stopped` 是终态（worker 里 reply 会
 * claim_terminal），之后同一个 turn 不应再出现事件。
 */
export function applyProfileEvent(
  pending: BotPendingItem[],
  event: ProfileBotEventWire,
  now: number,
): BotPendingItem[] {
  if (event.type === 'accepted') {
    // 只确认已有的乐观气泡；用户消息本身由读模型承载，这里不新增。
    const confirmed = pending.map((item) =>
      item.kind === 'local' && item.clientMsgId === event.client_msg_id
        ? { ...item, sent: true }
        : item,
    );
    return upsertTurn(confirmed, event.turn_id, now).next;
  }

  const { next, turn } = upsertTurn(pending, event.turn_id, now);
  const updated = { ...turn, tools: [...turn.tools], cards: [...turn.cards] };

  switch (event.type) {
    case 'thinking':
      updated.step = event.step;
      break;
    case 'tool_call': {
      const index = updated.tools.filter((call) => call.name === event.name).length;
      updated.tools.push({
        id: toolId(event.turn_id, event.name, index),
        name: event.name,
        kind: toolKind(event.name),
        status: 'running',
        title: event.name,
        input: JSON.stringify(event.arguments ?? null),
      });
      break;
    }
    case 'tool_result': {
      // 事件只带工具名：按名字匹配最早还没结束的那次调用。
      const open = updated.tools.find(
        (call) => call.name === event.name && call.status === 'running',
      );
      const result = {
        status: (event.is_error ? 'error' : 'success') as 'error' | 'success',
        output: event.output,
      };
      if (open) {
        Object.assign(open, result);
      } else {
        const index = updated.tools.filter((call) => call.name === event.name).length;
        updated.tools.push({
          id: toolId(event.turn_id, event.name, index),
          name: event.name,
          kind: toolKind(event.name),
          title: event.name,
          ...result,
        });
      }
      break;
    }
    case 'dispatched': {
      if (!updated.cards.some((card) => card.kind === 'dispatch' && card.sessionId === event.session_id)) {
        updated.cards.push({
          kind: 'dispatch',
          sessionId: event.session_id,
          status: 'running',
        });
      }
      break;
    }
    case 'reply':
      updated.text = event.text;
      updated.status = 'sent';
      break;
    case 'stopped':
    case 'parent_stopped':
      updated.status = 'sent';
      break;
    case 'failed':
      updated.status = 'error';
      updated.error = event.message;
      break;
  }

  return replaceTurn(next, updated);
}
