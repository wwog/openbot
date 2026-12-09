// botDraft：新建草稿到创建请求/头像外观的字段映射。

import { describe, expect, it } from 'vitest';
import type { AgentNewBotDraft } from '@openbot/ui';
import { draftToAvatar, draftToCreateBotInput } from './botDraft';

function draft(overrides: Partial<AgentNewBotDraft> = {}): AgentNewBotDraft {
  return {
    name: '  Sentry ',
    description: ' 前端实现  ',
    soul: ' 负责前端  ',
    tags: ['frontend'],
    level: 2,
    visibility: 'scope',
    scope: ' web ',
    plugins: ['browser'],
    kind: 'eyes',
    emoji: '🦊',
    color: '#c98a6b',
    shape: 3,
    ...overrides,
  };
}

describe('draftToCreateBotInput', () => {
  it('trims text fields and drops an empty workspace', () => {
    expect(draftToCreateBotInput(draft())).toEqual({
      name: 'Sentry',
      description: '前端实现',
      soul: '负责前端',
      tags: ['frontend'],
      level: 2,
      visibility: 'scope',
      scope: 'web',
      plugins: ['browser'],
    });
  });

  it('keeps a non-empty workspace', () => {
    expect(
      draftToCreateBotInput(draft({ workspace: ' /tmp/ws ' })).workspace,
    ).toBe('/tmp/ws');
  });
});

describe('draftToAvatar', () => {
  it('keeps color and shape for the eyes avatar', () => {
    expect(draftToAvatar(draft())).toEqual({
      color: '#c98a6b',
      shape: 3,
    });
  });

  it('does not override with an emoji unless the emoji mode is active', () => {
    expect(draftToAvatar(draft())).not.toHaveProperty('emoji');
    expect(draftToAvatar(draft({ kind: 'emoji' }))).toHaveProperty(
      'emoji',
      '🦊',
    );
  });

  it('keeps the picked image only in image mode', () => {
    expect(
      draftToAvatar(
        draft({ kind: 'image', imageUrl: 'data:image/webp;base64,xx' }),
      ).imageUrl,
    ).toBe('data:image/webp;base64,xx');
    expect(
      draftToAvatar(draft({ imageUrl: 'data:image/webp;base64,xx' })),
    ).not.toHaveProperty('imageUrl');
  });
});
