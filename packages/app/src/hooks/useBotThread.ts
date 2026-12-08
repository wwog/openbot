// 单个 Bot 线程的实时对话：登记线程、加载历史、订阅 BotTurn 事件、乐观发送与停止。
// 只持有 history / pending 两段状态并交给 domain/botProjection 投影；不做展示判断。
// 不负责 session 事件流（那是 useSessionStream），也不刷新工作区列表。

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { AgentMessageView } from '@openbot/ui';
import {
  applyProfileEvent,
  dropBotLocal,
  projectBotThread,
  type BotPendingItem,
} from '../domain/botProjection';
import {
  WorkspaceApiError,
  type BotStreamEvent,
  type ConversationMessageWire,
  type WorkspaceClient,
} from '../protocol/workspace';

/** 只依赖 BotThread 相关的方法；调用方与测试不必实现整个 WorkspaceClient。 */
export type BotThreadClient = Pick<
  WorkspaceClient,
  | 'ensureBotThread'
  | 'listBotThreadMessages'
  | 'sendBotMessage'
  | 'stopBotTurn'
  | 'subscribeBotThread'
>;

/** 读模型一次取多少条；Bot 自己每 turn 只采样最近 10–20 条，历史更长也只是展示。 */
const HISTORY_LIMIT = 50;

/** 线程不可用：不是使用者线程或已关闭，重试没有意义。 */
const UNUSABLE_THREAD_CODES = new Set(['thread_closed', 'thread_not_user']);

export interface BotThreadState {
  threadId: string | null;
  messages: AgentMessageView[];
  busy: boolean;
  connected: boolean;
  sending: boolean;
  error: string | null;
  /** 线程已关闭或不是使用者线程：输入框禁用，不重试。 */
  composerDisabled: boolean;
  send: (text: string) => Promise<boolean>;
  stop: () => Promise<void>;
}

/** 网关错误带「下一步」文案；界面需要它才能告诉用户现在能做什么。 */
function describeFailure(failure: unknown): string {
  if (failure instanceof WorkspaceApiError) {
    return failure.next ? `${failure.message}，${failure.next}` : failure.message;
  }
  return failure instanceof Error ? failure.message : '操作失败';
}

function isUnusableThread(failure: unknown): boolean {
  return failure instanceof WorkspaceApiError && UNUSABLE_THREAD_CODES.has(failure.code);
}

export function useBotThread(
  client: BotThreadClient | null,
  botId: string | null,
): BotThreadState {
  const [threadId, setThreadId] = useState<string | null>(null);
  const [history, setHistory] = useState<ConversationMessageWire[]>([]);
  const [pending, setPending] = useState<BotPendingItem[]>([]);
  const [connected, setConnected] = useState(false);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [composerDisabled, setComposerDisabled] = useState(false);
  const threadRef = useRef<string | null>(null);

  useEffect(() => {
    threadRef.current = null;
    setThreadId(null);
    setHistory([]);
    setPending([]);
    setConnected(false);
    setSending(false);
    setError(null);
    setComposerDisabled(false);
    if (!client || !botId) return undefined;

    let active = true;
    /** 事件流缺口：漏掉的事件无法回放，只能用读模型覆盖。 */
    let gapped = false;
    let unsubscribe: (() => void) | null = null;

    const reload = async (clearPending: boolean) => {
      const thread = threadRef.current;
      if (!thread) return;
      try {
        const messages = await client.listBotThreadMessages(botId, thread, HISTORY_LIMIT);
        if (!active) return;
        setHistory(messages);
        // 清空 pending 会丢掉缺口期间的工具卡（读模型只有消息文本），
        // 但保住的聊天记录比留住半张工具卡重要。
        if (clearPending) setPending([]);
        setError(null);
      } catch (failure) {
        if (!active) return;
        setError(describeFailure(failure));
      }
    };

    const onEvent = (event: BotStreamEvent) => {
      if (!active) return;
      switch (event.kind) {
        case 'open':
          setConnected(true);
          if (gapped) {
            gapped = false;
            void reload(true);
          }
          break;
        case 'error':
          gapped = true;
          setConnected(false);
          break;
        case 'lagged':
          gapped = false;
          void reload(true);
          break;
        case 'profile':
          setPending((current) => applyProfileEvent(current, event.event, Date.now()));
          break;
      }
    };

    const start = async () => {
      try {
        const thread = await client.ensureBotThread(botId);
        if (!active) return;
        threadRef.current = thread.id;
        setThreadId(thread.id);
        setComposerDisabled(thread.status !== 'active');
        // 先订阅再拉历史：事件流没有回放，反过来会丢掉两次请求之间的事件。
        unsubscribe = client.subscribeBotThread(botId, thread.id, onEvent);
        setConnected(true);
        await reload(false);
      } catch (failure) {
        if (!active) return;
        setError(describeFailure(failure));
      }
    };

    void start();
    return () => {
      active = false;
      unsubscribe?.();
      unsubscribe = null;
    };
  }, [client, botId]);

  const projected = useMemo(() => projectBotThread(history, pending), [history, pending]);

  const send = useCallback(
    async (text: string) => {
      const trimmed = text.trim();
      const thread = threadRef.current;
      if (!trimmed || !client || !botId || !thread) return false;
      const clientMsgId = crypto.randomUUID();
      setPending((current) => [
        ...current,
        { kind: 'local', clientMsgId, text: trimmed, ts: Date.now(), sent: false },
      ]);
      setSending(true);
      setError(null);
      try {
        await client.sendBotMessage(botId, thread, trimmed, clientMsgId);
        return true;
      } catch (failure) {
        // 回滚路径：撤回乐观气泡，输入内容由调用方保留，用户可原样重发。
        setPending((current) => dropBotLocal(current, clientMsgId));
        setError(describeFailure(failure));
        if (isUnusableThread(failure)) setComposerDisabled(true);
        return false;
      } finally {
        setSending(false);
      }
    },
    [client, botId],
  );

  const stop = useCallback(async () => {
    const thread = threadRef.current;
    if (!client || !botId || !thread) return;
    try {
      await client.stopBotTurn(botId, thread);
    } catch (failure) {
      setError(describeFailure(failure));
    }
  }, [client, botId]);

  return {
    threadId,
    messages: projected.messages,
    busy: projected.busy || sending,
    connected,
    sending,
    error,
    composerDisabled,
    send,
    stop,
  };
}
