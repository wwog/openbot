// 左侧工作区导航：会话（Bot / 自由会话）、项目、设置三栏。
// 只渲染列表与选中态；数据加载在 useWorkspace，路由在 App。
// 不负责消息流，也不直接调用协议。

import { Fragment, useMemo } from 'react';
import {
  Codroid,
  type AgentBotView,
  type AgentProjectView,
  type AgentSessionView,
} from '@openbot/ui';

export type WorkspaceTab = 'chats' | 'projects' | 'settings';

export interface WorkspaceSidebarProps {
  tab: WorkspaceTab;
  apiBase: string;
  bots: AgentBotView[];
  projects: AgentProjectView[];
  sessions: AgentSessionView[];
  activeBotId?: string;
  activeProjectId?: string;
  activeSessionId?: string;
  onTabChange: (tab: WorkspaceTab) => void;
  onSelectBot: (bot: AgentBotView) => void;
  onSelectProject: (project: AgentProjectView) => void;
  onSelectSession: (session: AgentSessionView) => void;
  onNewSession: () => void;
}

const NAV_ITEMS = [
  { id: 'chats', label: '会话', icon: 'chat' as const },
  { id: 'projects', label: '项目', icon: 'folder' as const },
  { id: 'settings', label: '设置', icon: 'settings' as const },
];

const TITLES: Record<WorkspaceTab, string> = {
  chats: '会话',
  projects: '项目',
  settings: '设置',
};

export function WorkspaceSidebar(props: WorkspaceSidebarProps) {
  const { bots, projects, sessions, tab } = props;

  const sessionsByBot = useMemo(() => {
    const map = new Map<string, AgentSessionView[]>();
    for (const session of sessions) {
      if (!session.botId) continue;
      const list = map.get(session.botId) ?? [];
      list.push(session);
      map.set(session.botId, list);
    }
    return map;
  }, [sessions]);

  const freeSessions = useMemo(
    () => sessions.filter((session) => !session.botId && !session.projectId),
    [sessions],
  );

  const sessionsByProject = useMemo(() => {
    const map = new Map<string, AgentSessionView[]>();
    for (const session of sessions) {
      if (!session.projectId) continue;
      const list = map.get(session.projectId) ?? [];
      list.push(session);
      map.set(session.projectId, list);
    }
    return map;
  }, [sessions]);

  const actions =
    tab === 'settings' ? undefined : (
      <button
        type="button"
        className="ob-iconButton"
        aria-label="新建会话"
        title="新建会话"
        onClick={props.onNewSession}
      >
        <Codroid.PlusIcon size={16} />
      </button>
    );

  return (
    <Codroid.SidebarFrame title={TITLES[tab]} actions={actions} footer={<Codroid.BottomNav items={NAV_ITEMS} active={tab} onSelect={(id) => props.onTabChange(id as WorkspaceTab)} />}>
      <div className="ob-sidebarRows">
        {tab === 'chats' ? (
          <>
            {bots.length > 0 ? (
              <Codroid.SectionHeader title="机器人" count={bots.length} />
            ) : null}
            {bots.map((bot) => {
              const owned = sessionsByBot.get(bot.id) ?? [];
              return (
                <Fragment key={bot.id}>
                  <Codroid.BotRow
                    bot={bot}
                    selected={props.activeBotId === bot.id}
                    onSelect={() => props.onSelectBot(bot)}
                  />
                  {owned.map((session) => (
                    <Codroid.SessionRow
                      key={session.id}
                      session={session}
                      depth={1}
                      selected={props.activeSessionId === session.id}
                      onSelect={() => props.onSelectSession(session)}
                    />
                  ))}
                </Fragment>
              );
            })}

            <Codroid.SectionHeader title="自由会话" count={freeSessions.length} />
            {freeSessions.length > 0 ? (
              freeSessions.map((session) => (
                <Codroid.SessionRow
                  key={session.id}
                  session={session}
                  selected={props.activeSessionId === session.id}
                  onSelect={() => props.onSelectSession(session)}
                />
              ))
            ) : (
              <p className="ob-sidebarHint">还没有会话，点右上角 + 开始。</p>
            )}
          </>
        ) : null}

        {tab === 'projects' ? (
          projects.length > 0 ? (
            projects.map((project) => {
              const projectSessions = sessionsByProject.get(project.id) ?? [];
              return (
                <Fragment key={project.id}>
                  <Codroid.ProjectRow
                    project={{ ...project, sessions: projectSessions }}
                    expanded
                    onToggle={() => props.onSelectProject(project)}
                    onAdd={() => props.onSelectProject(project)}
                    onSettings={() => props.onSelectProject(project)}
                  />
                  {projectSessions.map((session) => (
                    <Codroid.SessionRow
                      key={session.id}
                      session={session}
                      depth={1}
                      selected={props.activeSessionId === session.id}
                      onSelect={() => props.onSelectSession(session)}
                    />
                  ))}
                </Fragment>
              );
            })
          ) : (
            <p className="ob-sidebarHint">还没有项目。项目由网关工作区提供。</p>
          )
        ) : null}

        {tab === 'settings' ? (
          <div className="ob-sidebarHint">
            <p>服务器</p>
            <code>{props.apiBase}</code>
            <p>会话 {sessions.length} · 项目 {projects.length} · 机器人 {bots.length}</p>
          </div>
        ) : null}
      </div>
    </Codroid.SidebarFrame>
  );
}
