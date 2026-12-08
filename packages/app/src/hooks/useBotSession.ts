// Bot 会话业务：乐观发送与失败回滚、SSE 事件投影、连接与审批状态。
// 组件和视图不参与任何判断；协议调用只经注入的 ServerClient。

import { useCallback, useEffect, useRef, useState } from 'react';
import type { ChatMessage } from '@openbot/ui';
import type { ServerClient, ServerEvent } from '../protocol/server';

export interface BotSessionState {
  messages: ChatMessage[];
  draft: string;
  connected: boolean;
  sending: boolean;
  error: string | null;
  setDraft: (value: string) => void;
  send: () => Promise<void>;
  cancel: () => Promise<void>;
  resolveApproval: (
    approvalId: string,
    decision: 'approve' | 'deny',
    reason?: string,
  ) => Promise<void>;
}

export function textFromEvent(event: ServerEvent): string | null {
  const data = event.data ?? {};
  const payload = (data.payload ?? data) as Record<string, unknown>;
  if (typeof payload.text === 'string') return payload.text;
  if (Array.isArray(payload.parts)) {
    const text = payload.parts
      .map((part) =>
        part && typeof part === 'object' && 'content' in part && typeof part.content === 'string'
          ? part.content
          : '',
      )
      .join('')
      .trim();
    return text.length > 0 ? text : null;
  }
  return null;
}

export function useBotSession(
  client: ServerClient | null,
  sessionId: string,
): BotSessionState {
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [draft, setDraft] = useState('');
  const [connected, setConnected] = useState(false);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const seenSeq = useRef<Set<number>>(new Set());

  useEffect(() => {
    if (!client) return undefined;
    return client.subscribe(sessionId, (event) => {
      if (event.kind === 'connected') setConnected(true);
      if (event.kind === 'connection_lost') setConnected(false);
      if (typeof event.seq === 'number') {
        if (seenSeq.current.has(event.seq)) return;
        seenSeq.current.add(event.seq);
      }
      if (event.kind === 'user_input') return;
      const text = textFromEvent(event);
      if (text) {
        setMessages((previous) => [
          ...previous,
          { id: `srv_${event.seq ?? previous.length}`, role: 'bot', text },
        ]);
      }
    });
  }, [client, sessionId]);

  const send = useCallback(async () => {
    const text = draft.trim();
    if (!text || !client || sending) return;
    const id = `local_${crypto.randomUUID()}`;
    setMessages((previous) => [
      ...previous,
      { id, role: 'user', text, time: new Date().toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit' }), pending: true },
    ]);
    setDraft('');
    setSending(true);
    setError(null);
    try {
      await client.sendMessage(sessionId, text);
      setMessages((previous) =>
        previous.map((message) =>
          message.id === id ? { ...message, pending: false } : message,
        ),
      );
    } catch (failure) {
      // 回滚路径：撤回乐观消息并恢复输入，用户可原样重发。
      setMessages((previous) => previous.filter((message) => message.id !== id));
      setDraft(text);
      setError(failure instanceof Error ? failure.message : 'send failed');
    } finally {
      setSending(false);
    }
  }, [client, draft, sending, sessionId]);

  const cancel = useCallback(async () => {
    if (!client) return;
    await client.cancel(sessionId);
  }, [client, sessionId]);

  const resolveApproval = useCallback(
    async (approvalId: string, decision: 'approve' | 'deny', reason?: string) => {
      if (!client) return;
      await client.resolveApproval(sessionId, approvalId, decision, reason);
    },
    [client, sessionId],
  );

  return {
    messages,
    draft,
    connected,
    sending,
    error,
    setDraft,
    send,
    cancel,
    resolveApproval,
  };
}
