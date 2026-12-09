// 机器人头像外观：按 bot id 保存颜色/形状/表情/图片。只属于本机界面，不写入服务端。
// 图片在新建页已经裁成 128px 的 data URL，这里不做二次处理；坏值整体回落为空表。

import { useCallback, useEffect, useState } from 'react';
import type { AgentAvatarView } from '@openbot/ui';

const STORAGE_KEY = 'openbot.botAvatars.v1';

export type BotAvatarMap = Record<string, AgentAvatarView>;

function isOptionalString(value: unknown): boolean {
  return value === undefined || typeof value === 'string';
}

function isAvatarView(value: unknown): value is AgentAvatarView {
  if (!value || typeof value !== 'object') return false;
  const record = value as Record<string, unknown>;
  const shapeOk =
    record.shape === undefined ||
    (typeof record.shape === 'number' && Number.isInteger(record.shape));
  const eyeOk =
    record.eye === undefined ||
    record.eye === 'double' ||
    record.eye === 'round' ||
    record.eye === 'squint';
  return (
    isOptionalString(record.imageUrl) &&
    isOptionalString(record.emoji) &&
    isOptionalString(record.color) &&
    shapeOk &&
    eyeOk
  );
}

/** 读取本机头像偏好；坏 JSON 或坏条目一律丢弃，避免一张脏数据卡住列表。 */
export function readBotAvatars(): BotAvatarMap {
  if (typeof window === 'undefined') return {};
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    if (!parsed || typeof parsed !== 'object') return {};
    const result: BotAvatarMap = {};
    for (const [botId, avatar] of Object.entries(parsed)) {
      if (botId && isAvatarView(avatar)) result[botId] = avatar;
    }
    return result;
  } catch {
    return {};
  }
}

export interface BotAvatarsState {
  avatars: BotAvatarMap;
  setAvatar: (botId: string, avatar: AgentAvatarView) => void;
}

export function useBotAvatars(): BotAvatarsState {
  const [avatars, setAvatars] = useState<BotAvatarMap>(readBotAvatars);

  useEffect(() => {
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(avatars));
    } catch {
      // 隐私模式或配额满时只丢失持久化，不影响本次会话里的头像。
    }
  }, [avatars]);

  const setAvatar = useCallback((botId: string, avatar: AgentAvatarView) => {
    setAvatars((current) => ({ ...current, [botId]: avatar }));
  }, []);

  return { avatars, setAvatar };
}
