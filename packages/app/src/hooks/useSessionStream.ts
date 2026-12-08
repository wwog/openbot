// 单个会话的实时消息流：订阅 SSE、维护事件时间线、投影成 MessageView。
// 负责乐观发送与失败回滚；不做工作区列表刷新（见 useWorkspace）。
// 切换会话时清空时间线，旧连接的回调由 active 标记丢弃。

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { AgentMessageView } from '@openbot/ui';
import {
  dropLocal,
  projectTimeline,
  type TimelineItem,
} from '../domain/projection';
import type { StreamEvent, WorkspaceClient } from '../protocol/workspace';

/** SSE 回放可能很长；只保留最近事件，避免一次打开旧会话占满内存。 */
const MAX_EVENTS = 4000;

export interface SessionStreamState {
  messages: AgentMessageView[];
  busy: boolean;
  connected: boolean;
  sending: boolean;
  error: string | null;
  send: (text: string) => Promise<boolean>;
  cancel: () => Promise<void>;
  approve: (
    approvalId: string,
    decision: 'approve' | 'deny',
    reason?: string,
  ) => Promise<void>;
  retry: (message: AgentMessageView) => Promise<boolean>;
}

export function useSessionStream(
  client: WorkspaceClient | null,
  sessionId: string | null,
): SessionStreamState {
  const [timeline, setTimeline] = useState<TimelineItem[]>([]);
  const [connected, setConnected] = useState(false);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const seenSeq = useRef<Set<number>>(new Set());

  useEffect(() => {
    setTimeline([]);
    setConnected(false);
    setError(null);
    seenSeq.current = new Set();
    if (!client || !sessionId) return undefined;

    let active = true;
    const onEvent = (event: StreamEvent) => {
      if (!active) return;
      switch (event.kind) {
        case 'open':
          setConnected(true);
          break;
        case 'error':
          setConnected(false);
          break;
        case 'lagged':
          setConnected(false);
          break;
        case 'durable': {
          const seq = event.envelope.seq;
          if (seenSeq.current.has(seq)) return;
          seenSeq.current.add(seq);
          const item: TimelineItem = { kind: 'durable', envelope: event.envelope };
          setTimeline((previous) => [...previous, item].slice(-MAX_EVENTS));
          break;
        }
        case 'ephemeral': {
          const item: TimelineItem = { kind: 'ephemeral', event: event.event };
          setTimeline((previous) => [...previous, item].slice(-MAX_EVENTS));
          break;
        }
      }
    };
    const unsubscribe = client.subscribe(sessionId, onEvent);
    return () => {
      active = false;
      unsubscribe();
    };
  }, [client, sessionId]);

  const projected = useMemo(() => projectTimeline(timeline), [timeline]);

  const send = useCallback(
    async (text: string) => {
      const trimmed = text.trim();
      if (!trimmed || !client || !sessionId) return false;
      const clientMsgId = crypto.randomUUID();
      setTimeline((previous) => [
        ...previous,
        { kind: 'local', clientMsgId, text: trimmed, ts: Date.now() },
      ]);
      setSending(true);
      setError(null);
      try {
        await client.sendMessage(sessionId, trimmed, clientMsgId);
        return true;
      } catch (failure) {
        // 回滚路径：撤回乐观消息，输入内容由调用方保留。
        setTimeline((previous) => dropLocal(previous, clientMsgId));
        setError(failure instanceof Error ? failure.message : '发送失败');
        return false;
      } finally {
        setSending(false);
      }
    },
    [client, sessionId],
  );

  const cancel = useCallback(async () => {
    if (!client || !sessionId) return;
    try {
      await client.cancel(sessionId);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : '取消失败');
    }
  }, [client, sessionId]);

  const approve = useCallback(
    async (approvalId: string, decision: 'approve' | 'deny', reason?: string) => {
      if (!client || !sessionId) return;
      try {
        await client.resolveApproval(sessionId, approvalId, decision, reason);
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : '审批失败');
      }
    },
    [client, sessionId],
  );

  const retry = useCallback(
    (message: AgentMessageView) => send(message.content),
    [send],
  );

  return {
    messages: projected.messages,
    busy: projected.busy || sending,
    connected,
    sending,
    error,
    send,
    cancel,
    approve,
    retry,
  };
}
