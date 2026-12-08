// Session 消息流：Codroid.ConversationView 的薄封装，只搬数据与回调。
// 不画 header（顶部胶囊由路由栈按栈顶页渲染），不持有发送状态：
// 空气泡与忙碌态由投影结果决定。审批只暴露网关支持的 approve / deny 两种。
// Bot 直聊走 views/BotMessageView，两者是两类消息流。

import {
  Codroid,
  type AgentApprovalOptionView,
  type AgentApprovalView,
  type AgentMessageView,
} from '@openbot/ui';

export interface SessionMessageViewProps {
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

export function SessionMessageView(props: SessionMessageViewProps) {
  const { locale } = Codroid.useI18n();
  const en = locale === 'en';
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
        title=""
        messages={props.messages}
        typing={typing}
        typingLabel={en ? 'Thinking' : '正在思考'}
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
            title={en ? 'Start a conversation' : '开始对话'}
            description={
              props.connected
                ? en
                  ? 'Send a message; the bot replies here.'
                  : '输入消息，机器人会在这里回复。'
                : en
                  ? 'Connecting to the gateway event stream…'
                  : '正在连接网关事件流…'
            }
          />
        }
      />
    </div>
  );
}
