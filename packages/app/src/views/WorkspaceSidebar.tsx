// 左侧工作区导航：机器人（只有 Bot，平铺）、项目（项目会话 + 自由会话）、设置三栏。
// 设置栏内再分外观 / 模型 / 归档 / 调试 / 关于；只渲染列表与选中态。
// 数据加载在 useWorkspace，路由在 App；不负责消息流，也不直接调用协议。

import { Fragment, useMemo } from 'react';
import {
  Codroid,
  type AgentBotView,
  type AgentProjectView,
  type AgentSessionView,
} from '@openbot/ui';
import type { SettingsSection } from './SettingsPage';

export type WorkspaceTab = 'chats' | 'projects' | 'settings';

export interface WorkspaceSidebarProps {
  tab: WorkspaceTab;
  bots: AgentBotView[];
  projects: AgentProjectView[];
  sessions: AgentSessionView[];
  activeBotId?: string;
  activeProjectId?: string;
  activeSessionId?: string;
  settingsSection: SettingsSection;
  onTabChange: (tab: WorkspaceTab) => void;
  onSelectBot: (bot: AgentBotView) => void;
  onSelectProject: (project: AgentProjectView) => void;
  onSelectSession: (session: AgentSessionView) => void;
  onSelectSettings: (section: SettingsSection) => void;
  onNewBot: () => void;
  onNewSession: () => void;
}

const NAV_ICONS = {
  chats: 'chat',
  projects: 'folder',
  settings: 'settings',
} as const;

export function WorkspaceSidebar(props: WorkspaceSidebarProps) {
  const { t, locale } = Codroid.useI18n();
  const en = locale === 'en';
  const freeLabel = en ? 'Free chats' : '自由会话';
  const title =
    props.tab === 'chats'
      ? t('sidebar.bots')
      : props.tab === 'projects'
        ? t('sidebar.projects')
        : t('sidebar.settings');
  const navItems = [
    { id: 'chats', label: t('sidebar.bots'), icon: NAV_ICONS.chats },
    { id: 'projects', label: t('sidebar.projects'), icon: NAV_ICONS.projects },
    { id: 'settings', label: t('sidebar.settings'), icon: NAV_ICONS.settings },
  ];
  const { bots, projects, sessions, tab } = props;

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

  // 两个列表各有自己的「+」：机器人页新建 Bot，项目页新建 Session。
  const actions =
    tab === 'projects' ? (
      <button
        type="button"
        className="ob-iconButton"
        aria-label={t('sidebar.newSession')}
        title={t('sidebar.newSession')}
        onClick={props.onNewSession}
      >
        <Codroid.PlusIcon size={16} />
      </button>
    ) : tab === 'chats' ? (
      <button
        type="button"
        className="ob-iconButton"
        aria-label={t('sidebar.newBot')}
        title={t('sidebar.newBot')}
        onClick={props.onNewBot}
      >
        <Codroid.PlusIcon size={16} />
      </button>
    ) : undefined;

  return (
    <Codroid.SidebarFrame title={title} actions={actions} footer={<Codroid.BottomNav items={navItems} active={tab} onSelect={(id) => props.onTabChange(id as WorkspaceTab)} />}>
      <div className="ob-sidebarRows">
        {tab === 'chats' ? (
          bots.length > 0 ? (
            bots.map((bot) => (
              <Codroid.BotRow
                key={bot.id}
                bot={bot}
                selected={props.activeBotId === bot.id}
                onSelect={() => props.onSelectBot(bot)}
              />
            ))
          ) : (
            <p className="ob-sidebarHint">{t('sidebar.noBots')}</p>
          )
        ) : null}

        {tab === 'projects' ? (
          <>
            {projects.length > 0 ? (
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
              <p className="ob-sidebarHint">
                {en
                  ? 'No projects yet. Projects come from the gateway workspace.'
                  : '还没有项目。项目由网关工作区提供。'}
              </p>
            )}

            {freeSessions.length > 0 ? (
              <>
                <Codroid.SectionHeader title={freeLabel} count={freeSessions.length} />
                {freeSessions.map((session) => (
                  <Codroid.SessionRow
                    key={session.id}
                    session={session}
                    selected={props.activeSessionId === session.id}
                    onSelect={() => props.onSelectSession(session)}
                  />
                ))}
              </>
            ) : null}
          </>
        ) : null}

        {tab === 'settings' ? (
          <>
            <Codroid.SettingsRow
              label={t('sidebar.settingsAppearance')}
              icon={<Codroid.SunIcon size={14} />}
              selected={props.settingsSection === 'appearance'}
              chevron={false}
              onClick={() => props.onSelectSettings('appearance')}
            />
            <Codroid.SettingsRow
              label={t('sidebar.settingsModels')}
              icon={<Codroid.CubeIcon size={14} />}
              selected={props.settingsSection === 'models'}
              chevron={false}
              onClick={() => props.onSelectSettings('models')}
            />
            <Codroid.SettingsRow
              label={t('sidebar.settingsArchived')}
              icon={<Codroid.ArchiveIcon size={14} />}
              selected={props.settingsSection === 'archived'}
              chevron={false}
              onClick={() => props.onSelectSettings('archived')}
            />
            <Codroid.SettingsRow
              label={t('sidebar.settingsDebug')}
              icon={<Codroid.TerminalIcon size={14} />}
              selected={props.settingsSection === 'debug'}
              chevron={false}
              onClick={() => props.onSelectSettings('debug')}
            />
            <Codroid.SettingsRow
              label={t('sidebar.settingsAbout')}
              icon={<Codroid.InfoIcon size={14} />}
              selected={props.settingsSection === 'about'}
              chevron={false}
              onClick={() => props.onSelectSettings('about')}
            />
          </>
        ) : null}
      </div>
    </Codroid.SidebarFrame>
  );
}
