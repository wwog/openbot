// 工作区协议客户端：网关 REST 命令 + 会话 SSE。
// 只负责 HTTP 形状与事件类型，不做任何 UI 投影；投影在 domain/projection.ts。
// 组件与视图不直接触达这里，必须经 hooks 注入使用。

/** 会话生命周期；与网关 `SessionStatus` 的 snake_case 值一致。 */
export type SessionStatusWire =
  | 'creating'
  | 'active'
  | 'idle'
  | 'draining'
  | 'archived'
  | 'recovering'
  | 'failed';

/** 会话归属；与网关 `SessionOwner` 的 tagged 形状一致。 */
export type SessionOwnerWire =
  | { kind: 'user' }
  | { kind: 'project'; project_id: string }
  | { kind: 'bot'; bot_id: string }
  | { kind: 'system' };

export interface AgentRefWire {
  id: string;
  version: number;
}

export interface SessionInfoWire {
  session_id: string;
  agent: AgentRefWire;
  status: SessionStatusWire;
  cwd: string;
  created_at_ms: number;
  name?: string;
  project_id?: string;
  owner: SessionOwnerWire;
  node?: string;
}

export interface ProjectRecordWire {
  id: string;
  name: string;
  root_path: string;
  created_at_ms: number;
  updated_at_ms: number;
}

export interface BotRecordWire {
  profile: {
    id: string;
    name: string;
    soul: string;
    discovery: { description: string; tags: string[] };
    agent: AgentRefWire;
    session_template?: { workspace?: string };
  };
  created_at_ms: number;
  updated_at_ms: number;
}

/** 启动配置摘要；设置页展示当前供应商，不包含密钥值。 */
export interface ServerInfoWire {
  provider: string;
  model: string;
  protocol: string;
  base_url: string;
  api_key_configured: boolean;
  workspace: string;
  agent: string;
}

/** durable 事件的 `payload`：`event` 是类型名，`data` 是具体字段。 */
export interface DurablePayload {
  event: string;
  data?: Record<string, unknown>;
}

/** durable 事件信封；`seq` 单调，客户端用它去重与断线续传。 */
export interface DurableEnvelope {
  v?: number;
  session_id: string;
  seq: number;
  turn_id?: string | null;
  parent_turn_id?: string | null;
  trace_id?: string;
  ts_ms: number;
  kind: string;
  payload: DurablePayload;
}

/** 实时事件；不落盘、不带 seq。 */
export interface EphemeralWire {
  type: 'text_delta' | 'reasoning_delta' | 'status' | 'tool_progress' | 'model_retrying';
  session_id?: string;
  turn_id?: string;
  item_index?: number;
  text?: string;
  state?: string;
  message?: string;
  can_cancel?: boolean;
  call_id?: string;
  attempt?: number;
  reason?: string;
}

export type StreamEvent =
  | { kind: 'open' }
  | { kind: 'error' }
  | { kind: 'lagged' }
  | { kind: 'durable'; envelope: DurableEnvelope }
  | { kind: 'ephemeral'; event: EphemeralWire };

export interface CreateSessionInput {
  agentId?: string;
  agentVersion?: number;
  name?: string;
  projectId?: string;
  cwd?: string;
}

export interface WorkspaceClient {
  listBots(): Promise<BotRecordWire[]>;
  listProjects(): Promise<ProjectRecordWire[]>;
  listSessions(): Promise<SessionInfoWire[]>;
  getServerInfo(): Promise<ServerInfoWire>;
  createSession(input: CreateSessionInput): Promise<SessionInfoWire>;
  renameSession(sessionId: string, name: string): Promise<SessionInfoWire>;
  createProject(name: string, rootPath?: string): Promise<ProjectRecordWire>;
  deleteProject(projectId: string): Promise<void>;
  sendMessage(sessionId: string, text: string, clientMsgId: string): Promise<void>;
  cancel(sessionId: string): Promise<void>;
  resolveApproval(
    sessionId: string,
    approvalId: string,
    decision: 'approve' | 'deny',
    reason?: string,
  ): Promise<void>;
  subscribe(sessionId: string, onEvent: (event: StreamEvent) => void): () => void;
}

async function readError(response: Response): Promise<string> {
  try {
    const body = (await response.json()) as Record<string, unknown>;
    const message = body.message ?? body.error ?? body.code;
    if (typeof message === 'string' && message.trim()) return message;
  } catch {
    // 非 JSON 错误体：只保留状态码，避免把 HTML 错误页塞进界面。
  }
  return `服务器返回 ${response.status}`;
}

export function createWorkspaceClient(apiBase: string): WorkspaceClient {
  const base = apiBase.replace(/\/$/, '');

  async function request<T>(path: string, init?: RequestInit): Promise<T> {
    const response = await fetch(`${base}${path}`, {
      ...init,
      headers: {
        ...(init?.body ? { 'content-type': 'application/json' } : {}),
        ...init?.headers,
      },
    });
    if (!response.ok) {
      throw new Error(await readError(response));
    }
    if (response.status === 204) return undefined as T;
    return (await response.json()) as T;
  }

  return {
    listBots: () => request<BotRecordWire[]>('/api/bots'),
    listProjects: () => request<ProjectRecordWire[]>('/api/projects'),
    listSessions: () => request<SessionInfoWire[]>('/api/sessions?include_bot=true'),
    getServerInfo: () => request<ServerInfoWire>('/api/server'),

    async createSession(input) {
      const response = await request<SessionInfoWire & { session?: SessionInfoWire }>(
        '/api/sessions',
        {
          method: 'POST',
          body: JSON.stringify({
            agent_id: input.agentId,
            agent_version: input.agentVersion,
            name: input.name,
            project_id: input.projectId,
            cwd: input.cwd,
          }),
        },
      );
      return response.session ?? response;
    },

    renameSession: (sessionId, name) =>
      request<SessionInfoWire>(`/api/sessions/${sessionId}`, {
        method: 'PATCH',
        body: JSON.stringify({ name }),
      }),

    createProject: (name, rootPath) =>
      request<ProjectRecordWire>('/api/projects', {
        method: 'POST',
        body: JSON.stringify({ name, root_path: rootPath }),
      }),

    async deleteProject(projectId) {
      await request<void>(`/api/projects/${projectId}`, { method: 'DELETE' });
    },

    async sendMessage(sessionId, text, clientMsgId) {
      await request<unknown>(`/api/sessions/${sessionId}/messages`, {
        method: 'POST',
        body: JSON.stringify({ text, client_msg_id: clientMsgId }),
      });
    },

    async cancel(sessionId) {
      await request<unknown>(`/api/sessions/${sessionId}/cancel`, {
        method: 'POST',
        body: JSON.stringify({}),
      });
    },

    async resolveApproval(sessionId, approvalId, decision, reason) {
      await request<unknown>(
        `/api/sessions/${sessionId}/approvals/${approvalId}`,
        {
          method: 'POST',
          // request_user_input 的答案走同一个审批通道；空字符串不落库。
          body: JSON.stringify(reason ? { decision, reason } : { decision }),
        },
      );
    },

    subscribe(sessionId, onEvent) {
      // 网关先回放 durable（带 seq），再接实时总线；浏览器按 Last-Event-ID
      // 自动续传，所以这里只负责解析命名事件。
      const source = new EventSource(`${base}/api/sessions/${sessionId}/events`);
      source.onopen = () => onEvent({ kind: 'open' });
      source.onerror = () => onEvent({ kind: 'error' });
      const onDurable = (message: MessageEvent) => {
        try {
          onEvent({
            kind: 'durable',
            envelope: JSON.parse(String(message.data)) as DurableEnvelope,
          });
        } catch {
          onEvent({ kind: 'error' });
        }
      };
      const onEphemeral = (message: MessageEvent) => {
        try {
          onEvent({
            kind: 'ephemeral',
            event: JSON.parse(String(message.data)) as EphemeralWire,
          });
        } catch {
          onEvent({ kind: 'error' });
        }
      };
      const onLagged = () => onEvent({ kind: 'lagged' });
      source.addEventListener('durable', onDurable as EventListener);
      source.addEventListener('ephemeral', onEphemeral as EventListener);
      source.addEventListener('lagged', onLagged);
      return () => {
        source.removeEventListener('durable', onDurable as EventListener);
        source.removeEventListener('ephemeral', onEphemeral as EventListener);
        source.removeEventListener('lagged', onLagged);
        source.close();
      };
    },
  };
}
