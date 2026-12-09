// 新建机器人草稿 → 网关创建请求 / 本机头像外观的纯映射。
// 只做字段裁剪与去空白，不做校验；校验由表单与网关各自负责。

import type { AgentAvatarView, AgentNewBotDraft } from '@openbot/ui';
import type { CreateBotInput } from '../protocol/workspace';

export function draftToCreateBotInput(draft: AgentNewBotDraft): CreateBotInput {
  const workspace = draft.workspace?.trim();
  return {
    name: draft.name.trim(),
    description: draft.description.trim(),
    soul: draft.soul.trim(),
    tags: draft.tags,
    level: draft.level,
    visibility: draft.visibility,
    scope: draft.scope.trim(),
    ...(workspace ? { workspace } : {}),
    plugins: draft.plugins,
  };
}

/** 创建成功后的头像外观；图片模式没选图时不覆盖默认头像。 */
export function draftToAvatar(draft: AgentNewBotDraft): AgentAvatarView {
  const avatar: AgentAvatarView = {};
  if (draft.kind === 'image' && draft.imageUrl) avatar.imageUrl = draft.imageUrl;
  if (draft.kind === 'emoji' && draft.emoji) avatar.emoji = draft.emoji;
  if (draft.color) avatar.color = draft.color;
  if (draft.shape !== undefined) avatar.shape = draft.shape;
  return avatar;
}
