// 应用入口：Trae 风格的三栏工作区（左侧会话/项目、中间会话、右侧调度面板）。
// 只做状态编排与数据传递；协议在 protocol/，投影在 domain/projection.ts，
// 具体渲染在 views/。右侧面板默认隐藏，从项目页打开会话时叠在项目页之上。

import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Codroid,
  type AgentRoutePage,
  type AgentSessionView,
} from '@openbot/ui';
import { useServerConfig } from './hooks/useServerConfig';
import { useSessionStream } from './hooks/useSessionStream';
import { useWorkspace } from './hooks/useWorkspace';
import { useWorkspaceClient } from './hooks/useWorkspaceClient';
import {
  toBotView,
  toProjectView,
  toSessionView,
  toTaskView,
} from './domain/viewModels';
import { ChatPage } from './views/ChatPage';
import { DispatchPanel } from './views/DispatchPanel';
import { HomePage } from './views/HomePage';
import { SettingsPage } from './views/SettingsPage';
import { WorkspaceSidebar, type WorkspaceTab } from './views/WorkspaceSidebar';

const APPEARANCE = {
  theme: 'light',
  fontFamily: 'system',
  fontSize: 14,
  density: 'comfortable',
} as const;

const SIDEBAR_DEFAULT = 300;

export function App() {
  const config = useServerConfig();
  const client = useWorkspaceClient();
  const workspace = useWorkspace(client);

  const [tab, setTab] = useState<WorkspaceTab>('chats');
  const [selectedBotId, setSelectedBotId] = useState<string | null>(null);
  const [selectedProjectId, setSelectedProjectId] = useState<string | null>(null);
  const [selectedSessionId, setSelectedSessionId] = useState<string | null>(null);
  const [pushedSessionId, setPushedSessionId] = useState<string | null>(null);
  const [panelOpen, setPanelOpen] = useState(false);
  const [sidebarWidth, setSidebarWidth] = useState(SIDEBAR_DEFAULT);
  const [draft, setDraft] = useState('');

  const botViews = useMemo(() => workspace.bots.map(toBotView), [workspace.bots]);
  const projectViews = useMemo(
    () => workspace.projects.map(toProjectView),
    [workspace.projects],
  );
  const sessionViews = useMemo(
    () => workspace.sessions.map(toSessionView),
    [workspace.sessions],
  );

  // 项目标签下根页是项目，会话以推入页呈现；会话标签下选中会话就是根页。
  const activeSessionId = tab === 'projects' ? pushedSessionId : selectedSessionId;
  const activeSession = useMemo(
    () =>
      workspace.sessions.find((session) => session.session_id === activeSessionId) ??
      null,
    [workspace.sessions, activeSessionId],
  );
  const activeSessionView = useMemo(
    () => sessionViews.find((session) => session.id === activeSessionId),
    [sessionViews, activeSessionId],
  );
  const selectedBot = useMemo(
    () => workspace.bots.find((bot) => bot.profile.id === selectedBotId) ?? null,
    [workspace.bots, selectedBotId],
  );
  const selectedProject = useMemo(
    () => workspace.projects.find((project) => project.id === selectedProjectId) ?? null,
    [workspace.projects, selectedProjectId],
  );

  const stream = useSessionStream(client, activeSessionId);

  useEffect(() => {
    setDraft('');
  }, [activeSessionId]);

  // 首次加载后把最近一个会话放到主区域，避免启动即空白。
  const autoSelected = useRef(false);
  useEffect(() => {
    if (autoSelected.current || workspace.loading) return;
    autoSelected.current = true;
    const latest = [...workspace.sessions].sort(
      (a, b) => b.created_at_ms - a.created_at_ms,
    )[0];
    if (latest) {
      setSelectedSessionId(latest.session_id);
    } else if (workspace.projects[0]) {
      setTab('projects');
      setSelectedProjectId(workspace.projects[0].id);
    }
  }, [workspace.loading, workspace.sessions, workspace.projects]);

  const botNameById = useMemo(() => {
    const map: Record<string, string> = {};
    for (const bot of workspace.bots) map[bot.profile.id] = bot.profile.name;
    return map;
  }, [workspace.bots]);

  const projectNameById = useMemo(() => {
    const map: Record<string, string> = {};
    for (const project of workspace.projects) map[project.id] = project.name;
    return map;
  }, [workspace.projects]);

  const tasks = useMemo(() => {
    const scoped =
      tab === 'projects' && selectedProjectId
        ? workspace.sessions.filter((session) => session.project_id === selectedProjectId)
        : workspace.sessions;
    return [...scoped]
      .sort((a, b) => b.created_at_ms - a.created_at_ms)
      .slice(0, 50)
      .map(toTaskView);
  }, [workspace.sessions, tab, selectedProjectId]);

  const changeTab = (next: WorkspaceTab) => {
    setTab(next);
    if (next !== 'projects') setPushedSessionId(null);
  };

  const selectBot = (botId: string) => {
    setTab('chats');
    setPushedSessionId(null);
    setSelectedSessionId(null);
    setSelectedBotId(botId);
  };

  const selectProject = (projectId: string) => {
    setTab('projects');
    setSelectedSessionId(null);
    setPushedSessionId(null);
    setSelectedProjectId(projectId);
  };

  const openSession = (sessionId: string) => {
    const info = workspace.sessions.find((session) => session.session_id === sessionId);
    if (tab === 'projects' || info?.project_id) {
      setTab('projects');
      setSelectedProjectId(info?.project_id ?? selectedProjectId);
      setPushedSessionId(sessionId);
      return;
    }
    setTab('chats');
    setPushedSessionId(null);
    setSelectedSessionId(sessionId);
  };

  const startSession = async (context?: {
    projectId?: string;
    agentId?: string;
    agentVersion?: number;
    name?: string;
  }) => {
    const projectId = context?.projectId ?? (tab === 'projects' ? selectedProjectId ?? undefined : undefined);
    // 显式 agent 优先；否则会话标签下沿用当前机器人。
    const useBot = !context?.agentId && tab === 'chats' ? selectedBot : null;
    const created = await workspace.createSession({
      projectId,
      agentId: context?.agentId ?? useBot?.profile.agent.id,
      agentVersion: context?.agentVersion ?? useBot?.profile.agent.version,
      name: context?.name ?? useBot?.profile.name,
    });
    if (!created) return;
    setDraft('');
    if (projectId) {
      setTab('projects');
      setSelectedProjectId(projectId);
      setPushedSessionId(created.session_id);
      return;
    }
    setTab('chats');
    setPushedSessionId(null);
    setSelectedSessionId(created.session_id);
    if (useBot) setSelectedBotId(useBot.profile.id);
  };

  const popRoute = () => {
    if (pushedSessionId) {
      setPushedSessionId(null);
      return;
    }
    if (tab === 'chats' && selectedSessionId) {
      setSelectedSessionId(null);
      return;
    }
    if (tab === 'projects' && selectedProjectId) {
      setSelectedProjectId(null);
    }
  };

  const sessionPage = (view: AgentSessionView): AgentRoutePage => {
    const info = workspace.sessions.find((session) => session.session_id === view.id);
    const project = info?.project_id
      ? workspace.projects.find((item) => item.id === info.project_id)
      : undefined;
    return {
      key: `session:${view.id}`,
      capsule: {
        title: view.title,
        subtitle: project?.name,
      },
      overlayCapsule: true,
      node: (
        <ChatPage
          title={view.title}
          subtitle={project?.name}
          messages={stream.messages}
          busy={stream.busy}
          connected={stream.connected}
          error={stream.error ?? workspace.error}
          draft={draft}
          onDraftChange={setDraft}
          onSubmit={(value) => {
            setDraft('');
            void stream.send(value).then((ok) => {
              if (!ok) setDraft(value);
            });
          }}
          onStop={() => void stream.cancel()}
          onApprove={(approval) => void stream.approve(approval.id, 'approve')}
          onDeny={(approval) => void stream.approve(approval.id, 'deny')}
          onRetry={(message) => void stream.retry(message)}
          resetKey={view.id}
        />
      ),
    };
  };

  const pages: AgentRoutePage[] = [];
  if (tab === 'settings') {
    pages.push({
      key: 'settings',
      capsule: { title: '设置' },
      node: (
        <SettingsPage
          apiBase={config.apiBase}
          connected={stream.connected}
          error={workspace.error}
          botCount={workspace.bots.length}
          projectCount={workspace.projects.length}
          sessionCount={workspace.sessions.length}
        />
      ),
    });
  } else if (tab === 'projects') {
    if (selectedProject) {
      const projectSessions = sessionViews.filter(
        (session) => session.projectId === selectedProject.id,
      );
      pages.push({
        key: `project:${selectedProject.id}`,
        capsule: {
          title: selectedProject.name,
          subtitle: selectedProject.root_path,
        },
        node: (
          <HomePage
            title={selectedProject.name}
            subtitle={selectedProject.root_path}
            sessions={projectSessions}
            activeSessionId={pushedSessionId ?? undefined}
            emptyTitle="这个项目还没有会话"
            emptyHint="新建会话后，消息会出现在项目页里，返回仍回到项目。"
            startLabel="新建会话"
            onOpenSession={(session) => openSession(session.id)}
            onStartSession={() => void startSession({ projectId: selectedProject.id })}
          />
        ),
      });
      if (activeSessionView) pages.push(sessionPage(activeSessionView));
    }
  } else if (activeSessionView) {
    pages.push(sessionPage(activeSessionView));
  } else if (selectedBot) {
    const botSessions = sessionViews.filter(
      (session) => session.botId === selectedBot.profile.id,
    );
    pages.push({
      key: `bot:${selectedBot.profile.id}`,
      capsule: {
        title: selectedBot.profile.name,
        subtitle: selectedBot.profile.discovery.description,
      },
      node: (
        <HomePage
          title={selectedBot.profile.name}
          subtitle={selectedBot.profile.discovery.description}
          sessions={botSessions}
          emptyTitle="还没有与这个机器人对话"
          emptyHint="开始一个会话，机器人会用它的配置接手。"
          startLabel="开始新会话"
          onOpenSession={(session) => openSession(session.id)}
          onStartSession={() =>
            void startSession({
              agentId: selectedBot.profile.agent.id,
              agentVersion: selectedBot.profile.agent.version,
              name: selectedBot.profile.name,
            })
          }
        />
      ),
    });
  }

  const empty =
    workspace.loading && !workspace.sessions.length ? (
      <Codroid.EmptyState title="正在准备工作区" description="加载机器人、项目与会话…" />
    ) : (
      <Codroid.EmptyState
        title={tab === 'projects' ? '选择或新建项目' : '选择机器人或会话'}
        description={
          tab === 'projects'
            ? '左侧项目列表会显示项目内的会话。'
            : '从左侧选择一项，或新建会话开始。'
        }
        action={
          <Codroid.Button tone="primary" onClick={() => void startSession()}>
            新建会话
          </Codroid.Button>
        }
      />
    );

  const sidebar = (
    <WorkspaceSidebar
      tab={tab}
      apiBase={config.apiBase}
      bots={botViews}
      projects={projectViews}
      sessions={sessionViews}
      activeBotId={selectedBotId ?? undefined}
      activeProjectId={selectedProjectId ?? undefined}
      activeSessionId={activeSessionId ?? undefined}
      onTabChange={changeTab}
      onSelectBot={(bot) => selectBot(bot.id)}
      onSelectProject={(project) => selectProject(project.id)}
      onSelectSession={(session) => openSession(session.id)}
      onNewSession={() => void startSession()}
    />
  );

  return (
    <Codroid.I18nProvider>
      <Codroid.AppearanceProvider settings={APPEARANCE}>
        <Codroid.AppShell
          platform="mac"
          sidebarWidth={sidebarWidth}
          onSidebarWidthChange={setSidebarWidth}
          sidebar={sidebar}
        >
          <div className="ob-mainPane">
            <div className="ob-stack">
              <Codroid.RouteStack
                pages={pages}
                onBack={pages.length > 1 ? popRoute : undefined}
                empty={empty}
              />
              {!panelOpen ? (
                <button
                  type="button"
                  className="ob-panelToggle"
                  title="打开会话面板"
                  onClick={() => setPanelOpen(true)}
                >
                  <Codroid.PanelRightIcon size={16} />
                  <span>会话面板</span>
                </button>
              ) : null}
            </div>
            {panelOpen ? (
              <DispatchPanel
                tasks={tasks}
                activeId={activeSessionId ?? undefined}
                botNameById={botNameById}
                projectNameById={projectNameById}
                onOpen={(task) => openSession(task.id)}
                onClose={() => setPanelOpen(false)}
              />
            ) : null}
          </div>
        </Codroid.AppShell>
      </Codroid.AppearanceProvider>
    </Codroid.I18nProvider>
  );
}
