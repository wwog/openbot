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
  /** 会话级模型；缺省表示旧会话跟随 Agent 默认。 */
  model?: ModelRefWire | null;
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
  /** 项目可选开启记忆；开启后属于该项目的会话会注入 Project scope。 */
  memory_enabled: boolean;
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

/** 供应商下的模型能力；字段与 Rust 侧 camelCase 一致。 */
export interface ProviderModelWire {
  id: string;
  contextWindow: number;
  maxOutputTokens: number;
  enabled: boolean;
}

export interface ProviderWire {
  id: string;
  name: string;
  api: 'chat' | 'responses' | 'anthropic';
  baseUrl: string;
  apiKey: string;
  enabled: boolean;
  models: ProviderModelWire[];
}

export interface ProviderDraftWire {
  id?: string | null;
  name: string;
  api: 'chat' | 'responses' | 'anthropic';
  baseUrl: string;
  apiKey?: string | null;
  enabled: boolean;
  models: ProviderModelWire[];
}

export interface ModelRefWire {
  provider: string;
  model: string;
}

export interface ModelDefaultsWire {
  defaultModel: ModelRefWire | null;
  fastModel: ModelRefWire | null;
}

export interface ModelChoiceWire {
  provider: string;
  model: string;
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

/** BotThread；只用 id 与状态，其余字段（参与者/scope）由服务端校验。 */
export interface BotThreadWire {
  id: string;
  status: 'active' | 'closed';
}

/** BotThread 读模型里的一条消息；`seq` 在 thread 内单调。 */
export interface ConversationMessageWire {
  seq: number;
  conversation: string;
  role: 'user' | 'bot';
  text: string;
  at_ms: number;
}

/** BotTurn 的实时事件；`type` 与网关 `ProfileBotEvent` 的 snake_case 值一致。 */
interface ProfileBotEventBase {
  bot_id: string;
  thread_id: string;
  turn_id: string;
}

export type ProfileBotEventWire =
  | (ProfileBotEventBase & {
      type: 'accepted';
      client_msg_id: string;
      queue_position: number;
    })
  | (ProfileBotEventBase & { type: 'thinking'; step: number })
  | (ProfileBotEventBase & { type: 'tool_call'; name: string; arguments: unknown })
  | (ProfileBotEventBase & {
      type: 'tool_result';
      name: string;
      output: string;
      is_error: boolean;
    })
  | (ProfileBotEventBase & { type: 'reply'; text: string })
  | (ProfileBotEventBase & { type: 'dispatched'; session_id: string })
  | (ProfileBotEventBase & { type: 'stopped'; reason: string })
  | (ProfileBotEventBase & { type: 'parent_stopped'; parent_turn_id: string })
  | (ProfileBotEventBase & {
      type: 'failed';
      message: string;
      retryable: boolean;
    });

/** BotThread 事件流；服务端不回放，`lagged` 之后必须重拉历史。 */
export type BotStreamEvent =
  | { kind: 'open' }
  | { kind: 'error' }
  | { kind: 'lagged'; skipped?: number }
  | { kind: 'profile'; event: ProfileBotEventWire };

/** 网关错误信封 `{error:{code,message,retryable,next}}` 的客户端形态。 */
export interface WorkspaceApiErrorInit {
  status: number;
  code: string;
  message: string;
  next: string;
  retryable: boolean;
}

/** 带稳定 code 与「下一步」文案的协议错误；界面按 code 决定降级动作。 */
export class WorkspaceApiError extends Error {
  readonly status: number;
  readonly code: string;
  readonly next: string;
  readonly retryable: boolean;

  constructor(init: WorkspaceApiErrorInit) {
    super(init.message);
    this.name = 'WorkspaceApiError';
    this.status = init.status;
    this.code = init.code;
    this.next = init.next;
    this.retryable = init.retryable;
  }
}

export interface CreateSessionInput {
  agentId?: string;
  agentVersion?: number;
  name?: string;
  projectId?: string;
  cwd?: string;
}

/** 创建 Bot Profile 的输入；字段与网关 `POST /api/bots` 一一对应。 */
export interface CreateBotInput {
  name: string;
  soul: string;
  description: string;
  tags?: string[];
  level?: number;
  visibility?: 'public' | 'scope' | 'private';
  scope?: string;
  agentId?: string;
  agentVersion?: number;
  workspace?: string;
  plugins?: string[];
}

export interface WorkspaceClient {
  listBots(): Promise<BotRecordWire[]>;
  createBot(input: CreateBotInput): Promise<BotRecordWire>;
  listProjects(): Promise<ProjectRecordWire[]>;
  listSessions(): Promise<SessionInfoWire[]>;
  getServerInfo(): Promise<ServerInfoWire>;
  listProviders(): Promise<ProviderWire[]>;
  saveProvider(draft: ProviderDraftWire): Promise<ProviderWire>;
  deleteProvider(providerId: string): Promise<void>;
  listModels(): Promise<ModelChoiceWire[]>;
  getModelDefaults(): Promise<ModelDefaultsWire>;
  saveModelDefaults(defaults: ModelDefaultsWire): Promise<ModelDefaultsWire>;
  discoverModels(draft: ProviderDraftWire): Promise<{ models: ProviderModelWire[] }>;
  testModel(
    draft: ProviderDraftWire,
    model: string,
  ): Promise<{ ok: boolean; error?: string }>;
  createSession(input: CreateSessionInput): Promise<SessionInfoWire>;
  renameSession(sessionId: string, name: string): Promise<SessionInfoWire>;
  createProject(name: string, rootPath?: string, memoryEnabled?: boolean): Promise<ProjectRecordWire>;
  setProjectMemory(projectId: string, enabled: boolean): Promise<ProjectRecordWire>;
  deleteProject(projectId: string): Promise<void>;
  sendMessage(
    sessionId: string,
    text: string,
    clientMsgId: string,
    model?: ModelRefWire | null,
  ): Promise<void>;
  /** 切换会话模型；只影响之后启动的 turn。 */
  setSessionModel(sessionId: string, model: ModelRefWire): Promise<ModelRefWire>;
  getConfig(): Promise<import('./models').AppConfigWire>;
  saveConfig(config: import('./models').AppConfigWire): Promise<import('./models').AppConfigWire>;
  cancel(sessionId: string): Promise<void>;
  resolveApproval(
    sessionId: string,
    approvalId: string,
    decision: 'approve' | 'deny',
    reason?: string,
  ): Promise<void>;
  subscribe(sessionId: string, onEvent: (event: StreamEvent) => void): () => void;
  /** 登记使用者↔Bot 线程；线程 id 由服务端给，前端不自己拼。 */
  ensureBotThread(botId: string): Promise<BotThreadWire>;
  listBotThreadMessages(
    botId: string,
    threadId: string,
    limit?: number,
  ): Promise<ConversationMessageWire[]>;
  sendBotMessage(
    botId: string,
    threadId: string,
    text: string,
    clientMsgId: string,
  ): Promise<void>;
  stopBotTurn(botId: string, threadId: string, turnId?: string): Promise<void>;
  subscribeBotThread(
    botId: string,
    threadId: string,
    onEvent: (event: BotStreamEvent) => void,
  ): () => void;
}

async function readApiError(response: Response): Promise<WorkspaceApiError> {
  const status = response.status;
  try {
    const body = (await response.json()) as Record<string, unknown>;
    // 网关错误体是 `{error:{code,message,retryable,next}}`；把对象当字符串读会
    // 退化成「服务器返回 429」，队列满与线程关闭就再也分不出来。
    const envelope = body.error;
    if (envelope && typeof envelope === 'object') {
      const record = envelope as Record<string, unknown>;
      return new WorkspaceApiError({
        status,
        code: typeof record.code === 'string' ? record.code : 'http_error',
        message:
          typeof record.message === 'string' && record.message.trim()
            ? record.message
            : `服务器返回 ${status}`,
        next: typeof record.next === 'string' ? record.next : '',
        retryable: record.retryable === true,
      });
    }
    const message = body.message ?? body.code;
    if (typeof message === 'string' && message.trim()) {
      return new WorkspaceApiError({
        status,
        code: 'http_error',
        message,
        next: '',
        retryable: status >= 500,
      });
    }
  } catch {
    // 非 JSON 错误体：只保留状态码，避免把 HTML 错误页塞进界面。
  }
  return new WorkspaceApiError({
    status,
    code: 'http_error',
    message: `服务器返回 ${status}`,
    next: '',
    retryable: status >= 500,
  });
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
      throw await readApiError(response);
    }
    if (response.status === 204) return undefined as T;
    return (await response.json()) as T;
  }

  return {
    listBots: () => request<BotRecordWire[]>('/api/bots'),
    createBot: (input) =>
      request<BotRecordWire>('/api/bots', {
        method: 'POST',
        body: JSON.stringify({
          name: input.name,
          soul: input.soul,
          description: input.description,
          tags: input.tags ?? [],
          level: input.level,
          visibility: input.visibility,
          scope: input.scope,
          agent_id: input.agentId,
          agent_version: input.agentVersion,
          workspace: input.workspace,
          plugins: input.plugins ?? [],
        }),
      }),
    listProjects: () => request<ProjectRecordWire[]>('/api/projects'),
    listSessions: () => request<SessionInfoWire[]>('/api/sessions?include_bot=true'),
    getServerInfo: () => request<ServerInfoWire>('/api/server'),
    listProviders: () => request<ProviderWire[]>('/api/providers'),
    saveProvider: (draft) =>
      request<ProviderWire>('/api/providers', {
        method: 'POST',
        body: JSON.stringify(draft),
      }),
    async deleteProvider(providerId) {
      await request<void>(`/api/providers/${providerId}`, { method: 'DELETE' });
    },
    listModels: () => request<ModelChoiceWire[]>('/api/models'),
    getModelDefaults: () =>
      request<ModelDefaultsWire>('/api/model-defaults'),
    saveModelDefaults: (defaults) =>
      request<ModelDefaultsWire>('/api/model-defaults', {
        method: 'PUT',
        body: JSON.stringify(defaults),
      }),
    discoverModels: (draft) =>
      request<{ models: ProviderModelWire[] }>('/api/providers/discover', {
        method: 'POST',
        body: JSON.stringify(draft),
      }),
    testModel: (draft, model) =>
      request<{ ok: boolean; error?: string }>('/api/providers/test', {
        method: 'POST',
        body: JSON.stringify({ ...draft, model }),
      }),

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

    createProject: (name, rootPath, memoryEnabled) =>
      request<ProjectRecordWire>('/api/projects', {
        method: 'POST',
        body: JSON.stringify({
          name,
          root_path: rootPath,
          memory_enabled: memoryEnabled ?? false,
        }),
      }),

    setProjectMemory: (projectId, enabled) =>
      request<ProjectRecordWire>(`/api/projects/${projectId}/memory`, {
        method: 'PATCH',
        body: JSON.stringify({ enabled }),
      }),

    async deleteProject(projectId) {
      await request<void>(`/api/projects/${projectId}`, { method: 'DELETE' });
    },

    async sendMessage(sessionId, text, clientMsgId, model) {
      await request<unknown>(`/api/sessions/${sessionId}/messages`, {
        method: 'POST',
        body: JSON.stringify({
          text,
          client_msg_id: clientMsgId,
          ...(model ? { model } : {}),
        }),
      });
    },

    setSessionModel: (sessionId, model) =>
      request<ModelRefWire>(`/api/sessions/${sessionId}/model`, {
        method: 'PUT',
        body: JSON.stringify(model),
      }),

    getConfig: () => request<import('./models').AppConfigWire>('/api/config'),
    saveConfig: (config) =>
      request<import('./models').AppConfigWire>('/api/config', {
        method: 'PUT',
        body: JSON.stringify(config),
      }),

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

    ensureBotThread: (botId) =>
      request<BotThreadWire>(`/api/bots/${botId}/threads`, { method: 'POST' }),

    listBotThreadMessages: (botId, threadId, limit) =>
      request<ConversationMessageWire[]>(
        `/api/bots/${botId}/threads/${threadId}/messages?limit=${limit ?? 50}`,
      ),

    async sendBotMessage(botId, threadId, text, clientMsgId) {
      await request<unknown>(`/api/bots/${botId}/threads/${threadId}/messages`, {
        method: 'POST',
        body: JSON.stringify({ text, client_msg_id: clientMsgId }),
      });
    },

    async stopBotTurn(botId, threadId, turnId) {
      await request<unknown>(`/api/bots/${botId}/threads/${threadId}/stop`, {
        method: 'POST',
        // 不传 turn_id 就是停当前 turn；派生 Session 默认一并停。
        body: JSON.stringify(turnId ? { turn_id: turnId } : {}),
      });
    },

    subscribeBotThread(botId, threadId, onEvent) {
      // BotThread 流没有回放：漏掉的事件只能靠重拉历史补，所以这里只负责解析。
      const source = new EventSource(
        `${base}/api/bots/${botId}/threads/${threadId}/events`,
      );
      source.onopen = () => onEvent({ kind: 'open' });
      source.onerror = () => onEvent({ kind: 'error' });
      const onProfile = (message: MessageEvent) => {
        try {
          onEvent({
            kind: 'profile',
            event: JSON.parse(String(message.data)) as ProfileBotEventWire,
          });
        } catch {
          onEvent({ kind: 'error' });
        }
      };
      const onLagged = (message: MessageEvent) => {
        let skipped: number | undefined;
        try {
          const data = JSON.parse(String(message.data)) as { skipped?: number };
          skipped = typeof data.skipped === 'number' ? data.skipped : undefined;
        } catch {
          // 缺字段不影响处理：lagged 一律触发重拉。
        }
        onEvent({ kind: 'lagged', skipped });
      };
      source.addEventListener('bot_profile', onProfile as EventListener);
      source.addEventListener('lagged', onLagged as EventListener);
      return () => {
        source.removeEventListener('bot_profile', onProfile as EventListener);
        source.removeEventListener('lagged', onLagged as EventListener);
        source.close();
      };
    },
  };
}
