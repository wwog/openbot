// 应用入口：Trae 风格的三栏工作区（左侧会话/项目、中间会话、右侧调度面板）。
// 只做状态编排与数据传递；协议在 protocol/，投影在 domain/projection.ts，
// 具体渲染在 views/。右侧面板默认隐藏，从项目页打开会话时叠在项目页之上。

import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Codroid,
  type AgentNewBotDraft,
  type AgentRoutePage,
  type AgentSessionView,
} from '@openbot/ui';
import { useServerConfig } from './hooks/useServerConfig';
import { useModelSettings } from './hooks/useModelSettings';
import { useServerInfo } from './hooks/useServerInfo';
import { useBotAvatars } from './hooks/useBotAvatars';
import { useBotThread } from './hooks/useBotThread';
import { useSessionStream } from './hooks/useSessionStream';
import { useUiPreferences } from './hooks/useUiPreferences';
import { useWorkspace } from './hooks/useWorkspace';
import { useWorkspaceClient } from './hooks/useWorkspaceClient';
import { draftToAvatar, draftToCreateBotInput } from './domain/botDraft';
import {
  sessionTitle,
  toBotView,
  toProjectView,
  toSessionView,
  toTaskView,
} from './domain/viewModels';
import { BotMessageView } from './views/BotMessageView';
import { DispatchPanel } from './views/DispatchPanel';
import { ProjectPage } from './views/ProjectPage';
import { SessionMessageView } from './views/SessionMessageView';
import { SettingsPage, type SettingsSection } from './views/SettingsPage';
import { WorkspaceSidebar, type WorkspaceTab } from './views/WorkspaceSidebar';

const SIDEBAR_DEFAULT = 300;

export function App() {
  const config = useServerConfig();
  const client = useWorkspaceClient();
  const workspace = useWorkspace(client);
  const serverInfo = useServerInfo(client);
  const preferences = useUiPreferences();
  const modelState = useModelSettings(client);
  const botAvatars = useBotAvatars();
  const en = preferences.locale === 'en';

  const [tab, setTab] = useState<WorkspaceTab>('chats');
  const [selectedBotId, setSelectedBotId] = useState<string | null>(null);
  const [selectedProjectId, setSelectedProjectId] = useState<string | null>(null);
  const [newBotOpen, setNewBotOpen] = useState(false);
  const [pushedSessionId, setPushedSessionId] = useState<string | null>(null);
  const [panelOpen, setPanelOpen] = useState(false);
  const [settingsSection, setSettingsSection] =
    useState<SettingsSection>('appearance');
  const [sidebarWidth, setSidebarWidth] = useState(SIDEBAR_DEFAULT);
  const [draft, setDraft] = useState('');

  // 归档会话保留在服务端记录里，但不进入机器人/项目列表，只在设置页展示。
  const archivedSessions = useMemo(
    () => workspace.sessions.filter((session) => session.status === 'archived'),
    [workspace.sessions],
  );
  const activeSessions = useMemo(
    () => workspace.sessions.filter((session) => session.status !== 'archived'),
    [workspace.sessions],
  );

  const botViews = useMemo(
    () =>
      workspace.bots.map((bot) =>
        toBotView(bot, botAvatars.avatars[bot.profile.id]),
      ),
    [workspace.bots, botAvatars.avatars],
  );
  const projectViews = useMemo(
    () => workspace.projects.map(toProjectView),
    [workspace.projects],
  );
  const sessionViews = useMemo(
    () => activeSessions.map(toSessionView),
    [activeSessions],
  );

  // 会话只作为项目页的推入页存在；Bot 直聊不经过 Session。
  const activeSessionId = pushedSessionId;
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
  const botThread = useBotThread(client, selectedBotId);

  useEffect(() => {
    setDraft('');
  }, [activeSessionId, selectedBotId]);

  // 首次加载后选中第一个机器人，避免启动即空白。
  const autoSelected = useRef(false);
  useEffect(() => {
    if (autoSelected.current || workspace.loading) return;
    autoSelected.current = true;
    if (workspace.bots[0]) {
      setSelectedBotId(workspace.bots[0].profile.id);
    } else if (workspace.projects[0]) {
      setTab('projects');
      setSelectedProjectId(workspace.projects[0].id);
    }
  }, [workspace.loading, workspace.bots, workspace.projects]);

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
        ? activeSessions.filter((session) => session.project_id === selectedProjectId)
        : activeSessions;
    return [...scoped]
      .sort((a, b) => b.created_at_ms - a.created_at_ms)
      .slice(0, 50)
      .map(toTaskView);
  }, [activeSessions, tab, selectedProjectId]);

  const archivedItems = useMemo(
    () =>
      archivedSessions.map((session) => {
        const project = session.project_id
          ? workspace.projects.find((item) => item.id === session.project_id)
          : undefined;
        return {
          id: session.session_id,
          title: sessionTitle(session),
          updatedAt: session.created_at_ms,
          projectId: session.project_id ?? null,
          projectName: project?.name,
        };
      }),
    [archivedSessions, workspace.projects],
  );

  const changeTab = (next: WorkspaceTab) => {
    setTab(next);
    if (next !== 'projects') setPushedSessionId(null);
    if (next !== 'chats') setNewBotOpen(false);
  };

  const selectBot = (botId: string) => {
    setTab('chats');
    setNewBotOpen(false);
    setPushedSessionId(null);
    setSelectedBotId(botId);
  };

  const selectProject = (projectId: string) => {
    setTab('projects');
    setNewBotOpen(false);
    setPushedSessionId(null);
    setSelectedProjectId(projectId);
  };

  // 会话一律以推入页呈现：有项目就压在项目页上，没有项目就自己当根页。
  const openSession = (sessionId: string) => {
    const info = workspace.sessions.find((session) => session.session_id === sessionId);
    setTab('projects');
    setNewBotOpen(false);
    setSelectedProjectId(info?.project_id ?? null);
    setPushedSessionId(sessionId);
  };

  // 新建机器人压在机器人页之上；取消或创建成功后整页出栈。
  const openNewBot = () => {
    setTab('chats');
    setPushedSessionId(null);
    setNewBotOpen(true);
  };

  const createBot = async (draft: AgentNewBotDraft) => {
    const created = await workspace.createBot(draftToCreateBotInput(draft));
    botAvatars.setAvatar(created.profile.id, draftToAvatar(draft));
    setNewBotOpen(false);
    setSelectedBotId(created.profile.id);
  };

  // Bot 不建会话：只有项目页能新建 Session，agent 用服务端默认。
  const startSession = async (projectId?: string) => {
    const created = await workspace.createSession({ projectId });
    if (!created) return;
    setDraft('');
    setTab('projects');
    setSelectedProjectId(created.project_id ?? null);
    setPushedSessionId(created.session_id);
  };

  const popRoute = () => {
    if (newBotOpen) {
      setNewBotOpen(false);
      return;
    }
    if (pushedSessionId) {
      setPushedSessionId(null);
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
        <SessionMessageView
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
          onApprove={(approval, answer) =>
            void stream.approve(approval.id, 'approve', answer)
          }
          onDeny={(approval) => void stream.approve(approval.id, 'deny')}
          onRetry={(message) => void stream.retry(message)}
          resetKey={view.id}
        />
      ),
    };
  };

  // 设置页与 Codroid 一致，直接铺在主区域：页面自带头部（标题 / 副标题 /
  // 右侧操作）承担拖拽区与操作区，不再经过路由栈胶囊。
  const settingsNode =
    tab === 'settings' ? (
      <SettingsPage
        section={settingsSection}
        apiBase={config.apiBase}
        connected={stream.connected}
        error={workspace.error}
        botCount={workspace.bots.length}
        projectCount={workspace.projects.length}
        sessionCount={activeSessions.length}
        archivedCount={archivedSessions.length}
        archived={archivedItems}
        projects={projectViews.map((project) => ({
          id: project.id,
          name: project.name,
        }))}
        preferences={preferences}
        modelState={modelState}
        info={serverInfo.info}
        infoLoading={serverInfo.loading}
        infoError={serverInfo.error}
        onReloadInfo={serverInfo.reload}
      />
    ) : null;

  const pages: AgentRoutePage[] = [];
  if (tab === 'projects') {
    if (selectedProject) {
      const projectSessions = sessionViews.filter(
        (session) => session.projectId === selectedProject.id,
      );
      pages.push({
        key: `project:${selectedProject.id}`,
        capsule: {
          title: selectedProject.name,
          subtitle: selectedProject.root_path,
          // header 属于路由栈：页面只在胶囊里登记「新建会话」，自己不再画头部。
          actions: (
            <Codroid.Button
              tone="primary"
              onClick={() => void startSession(selectedProject.id)}
            >
              {en ? 'New session' : '新建会话'}
            </Codroid.Button>
          ),
        },
        node: (
          <ProjectPage
            sessions={projectSessions}
            activeSessionId={pushedSessionId ?? undefined}
            emptyTitle={en ? 'No sessions in this project' : '这个项目还没有会话'}
            emptyHint={
              en
                ? 'Use “New session” in the top right to start; messages appear on this project page.'
                : '用右上角的「新建会话」开始，消息会出现在项目页里。'
            }
            onOpenSession={(session) => openSession(session.id)}
          />
        ),
      });
    }
    // 自由会话没有项目页可压，自己当根页。
    if (activeSessionView) pages.push(sessionPage(activeSessionView));
  } else if (selectedBot) {
    pages.push({
      key: `bot:${selectedBot.profile.id}`,
      capsule: {
        title: selectedBot.profile.name,
        subtitle: selectedBot.profile.discovery.description,
        avatar: botAvatars.avatars[selectedBot.profile.id],
        avatarId: selectedBot.profile.id,
        avatarName: selectedBot.profile.name,
        status: botThread.busy ? 'busy' : 'online',
      },
      overlayCapsule: true,
      node: (
        <BotMessageView
          messages={botThread.messages}
          busy={botThread.busy}
          connected={botThread.connected}
          error={botThread.error}
          composerDisabled={botThread.composerDisabled}
          draft={draft}
          onDraftChange={setDraft}
          onSubmit={(value) => {
            setDraft('');
            void botThread.send(value).then((ok) => {
              if (!ok) setDraft(value);
            });
          }}
          onStop={() => void botThread.stop()}
          onOpenSession={openSession}
          resetKey={selectedBot.profile.id}
        />
      ),
    });
  }

  // 新建机器人页永远压在栈顶；机器人页在下面，返回时回到原来的对话。
  if (newBotOpen && tab === 'chats') {
    pages.push({
      key: 'new-bot',
      capsule: {
        title: en ? 'New bot' : '新建机器人',
      },
      node: (
        <Codroid.NewBotView
          onCreate={createBot}
          onCancel={() => setNewBotOpen(false)}
        />
      ),
    });
  }

  const empty =
    workspace.loading && !workspace.sessions.length ? (
      <Codroid.EmptyState
        title={en ? 'Preparing workspace' : '正在准备工作区'}
        description={
          en
            ? 'Loading bots, projects and sessions…'
            : '加载机器人、项目与会话…'
        }
      />
    ) : (
      <Codroid.EmptyState
        title={
          tab === 'projects'
            ? en
              ? 'Select or create a project'
              : '选择或新建项目'
            : en
              ? 'Select a bot'
              : '选择一个机器人'
        }
        description={
          tab === 'projects'
            ? en
              ? 'The project list on the left shows sessions inside each project.'
              : '左侧项目列表会显示项目内的会话。'
            : en
              ? 'Pick a bot on the left to start chatting.'
              : '从左侧选择一个机器人，直接开始对话。'
        }
      />
    );

  const sidebar = (
    <WorkspaceSidebar
      tab={tab}
      bots={botViews}
      projects={projectViews}
      sessions={sessionViews}
      activeBotId={selectedBotId ?? undefined}
      activeProjectId={selectedProjectId ?? undefined}
      activeSessionId={activeSessionId ?? undefined}
      settingsSection={settingsSection}
      onTabChange={changeTab}
      onSelectBot={(bot) => selectBot(bot.id)}
      onSelectProject={(project) => selectProject(project.id)}
      onSelectSession={(session) => openSession(session.id)}
      onSelectSettings={(section) => {
        setSettingsSection(section);
        setTab('settings');
      }}
      onNewBot={openNewBot}
      onNewSession={() => void startSession(selectedProjectId ?? undefined)}
    />
  );

  return (
    <Codroid.I18nProvider locale={preferences.locale}>
      <Codroid.AppearanceProvider
        settings={preferences.appearance}
        onChange={preferences.setAppearance}
      >
        <Codroid.AppShell
          platform="mac"
          sidebarWidth={sidebarWidth}
          onSidebarWidthChange={setSidebarWidth}
          sidebar={sidebar}
        >
          <div className="ob-mainPane">
            {settingsNode ? (
              <div className="ob-settingsPane">{settingsNode}</div>
            ) : (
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
                    aria-label={en ? 'Open session panel' : '打开会话面板'}
                    title={en ? 'Session panel' : '会话面板'}
                    onClick={() => setPanelOpen(true)}
                  >
                    <Codroid.PanelRightIcon size={16} />
                  </button>
                ) : null}
              </div>
            )}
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
