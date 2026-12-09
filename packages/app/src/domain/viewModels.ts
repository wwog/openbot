// 网关数据 → Codroid 视图模型的纯映射。
// 只做字段改名与状态归一，不推断权限、不发起请求；标题等展示规则集中在这里。

import type {
  AgentAvatarView,
  AgentBotView,
  AgentProjectView,
  AgentSessionView,
  AgentTaskView,
} from '@openbot/ui';
import type {
  BotRecordWire,
  ProjectRecordWire,
  SessionInfoWire,
  SessionStatusWire,
} from '../protocol/workspace';

/** 会话展示名：用户命名优先，其次按 id 尾部给一个稳定短名。 */
export function sessionTitle(session: SessionInfoWire): string {
  const name = session.name?.trim();
  if (name) return name;
  return `会话 ${session.session_id.slice(-8)}`;
}

/** Bot 归属的会话 id；非 Bot 会话返回 null。 */
export function botIdOf(session: SessionInfoWire): string | null {
  return session.owner.kind === 'bot' ? session.owner.bot_id : null;
}

export function toBotView(
  record: BotRecordWire,
  avatar?: AgentAvatarView,
): AgentBotView {
  return {
    id: record.profile.id,
    name: record.profile.name,
    role: record.profile.discovery.description,
    status: 'online',
    preview: record.profile.soul,
    lastActiveAt: record.updated_at_ms,
    ...(avatar ? { avatar } : {}),
  };
}

export function toProjectView(record: ProjectRecordWire): AgentProjectView {
  // botId 为空字符串：项目属于根分区，不挂到某个机器人下重复出现。
  return {
    id: record.id,
    botId: '',
    name: record.name,
    path: record.root_path,
    memoryEnabled: record.memory_enabled,
    sessions: [],
  };
}

function sessionStatus(status: SessionStatusWire): AgentSessionView['status'] {
  switch (status) {
    case 'active':
      return 'running';
    case 'failed':
      return 'error';
    case 'creating':
    case 'recovering':
      return 'waiting';
    default:
      return 'idle';
  }
}

export function toSessionView(session: SessionInfoWire): AgentSessionView {
  return {
    id: session.session_id,
    botId: botIdOf(session) ?? '',
    projectId: session.project_id ?? null,
    title: sessionTitle(session),
    timestamp: session.created_at_ms,
    status: sessionStatus(session.status),
  };
}

/** 右侧调度面板的任务卡：把会话生命周期折成任务状态。 */
export function toTaskView(session: SessionInfoWire): AgentTaskView {
  const status = (() => {
    switch (session.status) {
      case 'active':
        return 'running' as const;
      case 'creating':
      case 'recovering':
        return 'queued' as const;
      case 'failed':
        return 'failed' as const;
      case 'archived':
        return 'cancelled' as const;
      default:
        return 'done' as const;
    }
  })();
  return {
    id: session.session_id,
    title: sessionTitle(session),
    status,
    projectId: session.project_id,
    botId: botIdOf(session) ?? undefined,
    summary: compactPath(session.cwd),
    createdAt: session.created_at_ms,
    updatedAt: session.created_at_ms,
  };
}

/** 工作目录在卡片里只保留尾部两级，避免长路径撑破布局。 */
function compactPath(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts.slice(-2).join('/');
}
