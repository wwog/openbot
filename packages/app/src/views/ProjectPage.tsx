// 项目主页：项目内的会话列表与空态。
// 只做展示与回调转发；不画 header——身份栏与「新建会话」由路由栈按栈顶页的胶囊渲染，
// 页面再画一遍就会出现两套头部。也不含消息流，不读全局状态。

import { Codroid, type AgentSessionView } from '@openbot/ui';

export interface ProjectPageProps {
  sessions: AgentSessionView[];
  activeSessionId?: string;
  emptyTitle: string;
  emptyHint: string;
  onOpenSession: (session: AgentSessionView) => void;
}

export function ProjectPage(props: ProjectPageProps) {
  const { locale } = Codroid.useI18n();
  return (
    <div className="ob-page">
      <div className="ob-pageBody">
        <Codroid.SectionHeader
          title={locale === 'en' ? 'Sessions' : '会话'}
          count={props.sessions.length}
        />
        {props.sessions.length > 0 ? (
          <div className="ob-pageSessions">
            {props.sessions.map((session) => (
              <Codroid.SessionRow
                key={session.id}
                session={session}
                selected={props.activeSessionId === session.id}
                onSelect={() => props.onOpenSession(session)}
              />
            ))}
          </div>
        ) : (
          <Codroid.EmptyState
            compact
            title={props.emptyTitle}
            description={props.emptyHint}
          />
        )}
      </div>
    </div>
  );
}
