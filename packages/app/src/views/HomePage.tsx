// 项目 / 机器人主页：标题、路径与项目内会话列表。
// 只做展示与回调转发；新建会话由 App 调协议。
// 不含消息流，也不读全局状态。

import {
  Codroid,
  type AgentSessionView,
} from '@openbot/ui';

export interface HomePageProps {
  title: string;
  subtitle?: string;
  sessions: AgentSessionView[];
  activeSessionId?: string;
  emptyTitle: string;
  emptyHint: string;
  startLabel: string;
  onOpenSession: (session: AgentSessionView) => void;
  onStartSession: () => void;
}

export function HomePage(props: HomePageProps) {
  return (
    <div className="ob-page">
      <header className="ob-pageHead">
        <div className="ob-pageTitles">
          <h1>{props.title}</h1>
          {props.subtitle ? <p className="ob-pagePath">{props.subtitle}</p> : null}
        </div>
        <Codroid.Button tone="primary" onClick={props.onStartSession}>
          {props.startLabel}
        </Codroid.Button>
      </header>

      <div className="ob-pageBody">
        <Codroid.SectionHeader title="会话" count={props.sessions.length} />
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
            action={
              <Codroid.Button tone="primary" onClick={props.onStartSession}>
                {props.startLabel}
              </Codroid.Button>
            }
          />
        )}
      </div>
    </div>
  );
}
