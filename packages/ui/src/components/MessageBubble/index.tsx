// 消息气泡：用户右对齐带时间戳，Bot 左对齐；pending 表示尚未 committed。

import type { ChatMessage } from '../../types';

export interface MessageBubbleProps {
  message: ChatMessage;
}

export function MessageBubble({ message }: MessageBubbleProps) {
  return (
    <div
      className={`ob-bubble ob-bubble--${message.role}`}
      data-role={message.role}
      data-pending={message.pending === true}
    >
      <div>{message.text}</div>
      {message.time ? <div className="ob-bubble__time">{message.time}</div> : null}
    </div>
  );
}
