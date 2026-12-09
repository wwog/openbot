// 工作区数据：Bot、项目、会话的加载与增量刷新。
// 只持有服务端列表；选中项、路由与右侧面板开关属于 App 的界面状态。
// 刷新串行化：后发请求覆盖先发结果，避免慢请求把新数据冲掉。

import { useCallback, useEffect, useRef, useState } from 'react';
import type {
  BotRecordWire,
  CreateBotInput,
  CreateSessionInput,
  ProjectRecordWire,
  SessionInfoWire,
  WorkspaceClient,
} from '../protocol/workspace';

const REFRESH_MS = 10_000;

export interface WorkspaceData {
  bots: BotRecordWire[];
  projects: ProjectRecordWire[];
  sessions: SessionInfoWire[];
  loading: boolean;
  error: string | null;
  refresh: () => Promise<void>;
  /** 创建失败会抛出原错误；新建表单需要就地展示服务端文案。 */
  createBot: (input: CreateBotInput) => Promise<BotRecordWire>;
  createSession: (input: CreateSessionInput) => Promise<SessionInfoWire | null>;
  createProject: (
    name: string,
    rootPath?: string,
    memoryEnabled?: boolean,
  ) => Promise<ProjectRecordWire | null>;
  setProjectMemory: (projectId: string, enabled: boolean) => Promise<void>;
  deleteProject: (projectId: string) => Promise<void>;
}

export function useWorkspace(client: WorkspaceClient | null): WorkspaceData {
  const [bots, setBots] = useState<BotRecordWire[]>([]);
  const [projects, setProjects] = useState<ProjectRecordWire[]>([]);
  const [sessions, setSessions] = useState<SessionInfoWire[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const generation = useRef(0);

  const refresh = useCallback(async () => {
    if (!client) return;
    const current = ++generation.current;
    try {
      const [nextBots, nextProjects, nextSessions] = await Promise.all([
        client.listBots(),
        client.listProjects(),
        client.listSessions(),
      ]);
      if (current !== generation.current) return;
      setBots(nextBots);
      setProjects(nextProjects);
      setSessions(nextSessions);
      setError(null);
    } catch (failure) {
      if (current !== generation.current) return;
      setError(failure instanceof Error ? failure.message : '工作区加载失败');
    } finally {
      if (current === generation.current) setLoading(false);
    }
  }, [client]);

  useEffect(() => {
    if (!client) {
      setLoading(false);
      return undefined;
    }
    void refresh();
    const timer = window.setInterval(() => void refresh(), REFRESH_MS);
    return () => window.clearInterval(timer);
  }, [client, refresh]);

  const createBot = useCallback(
    async (input: CreateBotInput) => {
      if (!client) throw new Error('网关未连接');
      try {
        const created = await client.createBot(input);
        setBots((previous) => [
          created,
          ...previous.filter((item) => item.profile.id !== created.profile.id),
        ]);
        setError(null);
        return created;
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : '创建机器人失败');
        throw failure;
      }
    },
    [client],
  );

  const createSession = useCallback(
    async (input: CreateSessionInput) => {
      if (!client) return null;
      try {
        const created = await client.createSession(input);
        setSessions((previous) => {
          const rest = previous.filter((item) => item.session_id !== created.session_id);
          return [created, ...rest];
        });
        setError(null);
        return created;
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : '创建会话失败');
        return null;
      }
    },
    [client],
  );

  const createProject = useCallback(
    async (name: string, rootPath?: string, memoryEnabled?: boolean) => {
      if (!client) return null;
      try {
        const created = await client.createProject(name, rootPath, memoryEnabled);
        setProjects((previous) => [...previous, created]);
        setError(null);
        return created;
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : '创建项目失败');
        return null;
      }
    },
    [client],
  );

  const setProjectMemory = useCallback(
    async (projectId: string, enabled: boolean) => {
      if (!client) return;
      try {
        const updated = await client.setProjectMemory(projectId, enabled);
        setProjects((previous) =>
          previous.map((item) => (item.id === projectId ? updated : item)),
        );
        setError(null);
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : '更新项目记忆失败');
      }
    },
    [client],
  );

  const deleteProject = useCallback(
    async (projectId: string) => {
      if (!client) return;
      try {
        await client.deleteProject(projectId);
        setProjects((previous) => previous.filter((item) => item.id !== projectId));
        setSessions((previous) =>
          previous.filter((item) => item.project_id !== projectId),
        );
        setError(null);
      } catch (failure) {
        setError(failure instanceof Error ? failure.message : '删除项目失败');
      }
    },
    [client],
  );

  return {
    bots,
    projects,
    sessions,
    loading,
    error,
    refresh,
    createBot,
    createSession,
    createProject,
    setProjectMemory,
    deleteProject,
  };
}
