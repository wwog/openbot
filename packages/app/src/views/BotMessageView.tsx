// Bot 直聊消息流：Codroid.BotChatView 的薄封装，只搬数据与回调。
// 不画 header（顶部胶囊由路由栈按栈顶页渲染），不接审批与执行模式：
// BotTurn 只读、审批由 Bot 自己中介，mode/planning 属于 Session 语义。
// 数据来自 useBotThread；发送失败时输入内容由调用方保留。

import { Codroid, type AgentMessageView } from '@openbot/ui';

export interface BotMessageViewProps {
  messages: AgentMessageView[];
  busy: boolean;
  connected: boolean;
  error: string | null;
  /** 线程已关闭或不是使用者线程：输入框禁用。 */
  composerDisabled: boolean;
  draft: string;
  onDraftChange: (value: string) => void;
  onSubmit: (value: string) => void;
  onStop: () => void;
  /** 点执行卡片时推入它引用的 Session 消息流。 */
  onOpenSession: (sessionId: string) => void;
  resetKey: string;
}

export function BotMessageView(props: BotMessageViewProps) {
  const last = props.messages.at(-1);
  const { locale } = Codroid.useI18n();
  const en = locale === 'en';
  const typing = props.busy && (!last || last.role !== 'assistant' || !last.content);

  return (
    <div className="ob-chatPage">
      {props.error ? <div className="ob-banner">{props.error}</div> : null}
      <Codroid.BotChatView
        messages={props.messages}
        typing={typing}
        typingLabel={en ? 'Thinking' : '正在思考'}
        busy={props.busy}
        composerValue={props.draft}
        onComposerChange={props.onDraftChange}
        onComposerSubmit={(value) => props.onSubmit(value)}
        onStop={props.onStop}
        composerDisabled={props.composerDisabled}
        onOpenSession={props.onOpenSession}
        resetKey={props.resetKey}
        emptyState={
          <Codroid.EmptyState
            title={en ? 'Start a conversation' : '开始对话'}
            description={
              props.connected
                ? en
                  ? 'Send a message; the bot answers with its own memory and context.'
                  : '直接发消息，Bot 会用它自己的记忆与上下文回答。'
                : en
                  ? 'Connecting to the bot event stream…'
                  : '正在连接 Bot 事件流…'
            }
          />
        }
      />
    </div>
  );
}
