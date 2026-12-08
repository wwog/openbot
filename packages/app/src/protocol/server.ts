// 应用层唯一的协议交互点：HTTP 命令 + SSE 事件流。
// 组件层与视图层禁止直接触达这里；业务 Hook 通过注入 client 使用。

export interface ServerEvent {
  kind: string;
  seq?: number;
  data?: Record<string, unknown>;
}

export interface ServerClient {
  sendMessage(sessionId: string, text: string): Promise<{ accepted: boolean }>;
  cancel(sessionId: string): Promise<void>;
  resolveApproval(
    sessionId: string,
    approvalId: string,
    decision: 'approve' | 'deny',
    reason?: string,
  ): Promise<void>;
  subscribe(sessionId: string, onEvent: (event: ServerEvent) => void): () => void;
}

function url(apiBase: string, path: string): string {
  return `${apiBase.replace(/\/$/, '')}${path}`;
}

async function post(path: string, body: unknown): Promise<void> {
  const response = await fetch(path, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
  });
  if (!response.ok) {
    throw new Error(`server returned ${response.status}`);
  }
}

export function createServerClient(apiBase: string): ServerClient {
  return {
    async sendMessage(sessionId, text) {
      await post(url(apiBase, `/api/sessions/${sessionId}/messages`), {
        client_msg_id: crypto.randomUUID(),
        parts: [{ type: 'text', content: text }],
      });
      return { accepted: true };
    },
    async cancel(sessionId) {
      await post(url(apiBase, `/api/sessions/${sessionId}/cancel`), {});
    },
    async resolveApproval(sessionId, approvalId, decision, reason) {
      await post(
        url(apiBase, `/api/sessions/${sessionId}/approvals/${approvalId}`),
        reason ? { decision, reason } : { decision },
      );
    },
    subscribe(sessionId, onEvent) {
      // EventSource 自带断线重连；Last-Event-ID 由浏览器按 seq 维护。
      const source = new EventSource(url(apiBase, `/api/sessions/${sessionId}/events`));
      source.onopen = () => onEvent({ kind: 'connected' });
      source.onerror = () => onEvent({ kind: 'connection_lost' });
      source.onmessage = (message) => {
        try {
          onEvent(JSON.parse(message.data as string) as ServerEvent);
        } catch {
          onEvent({ kind: 'malformed_event' });
        }
      };
      return () => source.close();
    },
  };
}
