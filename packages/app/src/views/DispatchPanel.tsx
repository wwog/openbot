// 右侧调度面板：当前工作区里的会话 / 任务卡片，默认由 App 隐藏。
// 卡片可点，底部整宽「打开会话」把任务推入会话页（项目页时叠在项目页之上）。
// 不加载数据；任务列表与名称映射由 App 传入。

import { Codroid, type AgentTaskView } from '@openbot/ui';

export interface DispatchPanelProps {
  tasks: AgentTaskView[];
  activeId?: string;
  botNameById: Record<string, string>;
  projectNameById: Record<string, string>;
  onOpen: (task: AgentTaskView) => void;
  onClose: () => void;
}

export function DispatchPanel(props: DispatchPanelProps) {
  const { locale } = Codroid.useI18n();
  const en = locale === 'en';
  return (
    <aside className="ob-panel" aria-label={en ? 'Session panel' : '会话面板'}>
      <header className="ob-panelHead">
        <span className="ob-panelTitle">{en ? 'Sessions' : '会话'}</span>
        <button
          type="button"
          className="ob-iconButton"
          aria-label={en ? 'Collapse session panel' : '收起会话面板'}
          title={en ? 'Collapse' : '收起'}
          onClick={props.onClose}
        >
          <Codroid.ChevronsRightIcon size={16} />
        </button>
      </header>

      <div className="ob-panelBody">
        {props.tasks.length > 0 ? (
          props.tasks.map((task) => (
            <div className="ob-taskCard" key={task.id} data-active={props.activeId === task.id || undefined}>
              <Codroid.TaskCard
                task={task}
                selected={props.activeId === task.id}
                botName={task.botId ? props.botNameById[task.botId] : undefined}
                projectName={
                  task.projectId ? props.projectNameById[task.projectId] : undefined
                }
                onSelect={() => props.onOpen(task)}
              />
              <Codroid.Button tone="primary" onClick={() => props.onOpen(task)}>
                {en ? 'Open session' : '打开会话'}
              </Codroid.Button>
            </div>
          ))
        ) : (
          <Codroid.EmptyState
            compact
            title={en ? 'No sessions yet' : '还没有会话'}
            description={
              en
                ? 'Start a task from a project page or the sidebar session list.'
                : '从项目页或左侧会话列表开始一个任务。'
            }
          />
        )}
      </div>
    </aside>
  );
}
