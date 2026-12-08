// 会话页：Codroid 消息流 + 输入区，右侧面板的开关由 App 提供。
// 只搬数据与回调，不持有发送状态；空气泡与忙碌态由投影结果决定。
// 审批选项只暴露网关支持的 approve / deny 两种。

import {
  Codroid,
  type AgentApprovalOptionView,
  type AgentApprovalView,
  type AgentMessageView,
} from '@openbot/ui';

export interface ChatPageProps {
  title: string;
  subtitle?: string;
  messages: AgentMessageView[];
  busy: boolean;
  connected: boolean;
  error: string | null;
  draft: string;
  onDraftChange: (value: string) => void;
  onSubmit: (value: string) => void;
  onStop: () => void;
  onApprove: (approval: AgentApprovalView, answer?: string) => void;
  onDeny: (approval: AgentApprovalView) => void;
  onRetry: (message: AgentMessageView) => void;
  resetKey: string;
}

export function ChatPage(props: ChatPageProps) {
  const last = props.messages.at(-1);
  const typing = props.busy && (!last || last.role !== 'assistant' || !last.content);

  const handleApprove = (
    approval: AgentApprovalView,
    option?: AgentApprovalOptionView,
    answer?: string,
  ) => {
    if (option === 'deny') {
      props.onDeny(approval);
      return;
    }
    props.onApprove(approval, answer);
  };

  return (
    <div className="ob-chatPage">
      {props.error ? <div className="ob-banner">{props.error}</div> : null}
      <Codroid.ConversationView
        showHeader={false}
        title={props.title}
        subtitle={props.subtitle}
        messages={props.messages}
        typing={typing}
        typingLabel="正在思考"
        running={props.busy}
        busy={props.busy}
        composerValue={props.draft}
        onComposerChange={props.onDraftChange}
        onComposerSubmit={(value) => props.onSubmit(value)}
        onStop={props.onStop}
        onApprove={handleApprove}
        onDeny={props.onDeny}
        onRetry={props.onRetry}
        resetKey={props.resetKey}
        emptyState={
          <Codroid.EmptyState
            title="开始对话"
            description={
              props.connected
                ? '输入消息，机器人会在这里回复。'
                : '正在连接网关事件流…'
            }
          />
        }
      />
    </div>
  );
}
