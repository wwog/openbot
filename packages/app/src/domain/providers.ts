// 供应商协议 → 设置页视图模型的映射与预设。
// 纯函数，不做 IO；视图字段名与 Codroid 设置组件保持一致。

import { Codroid } from '@openbot/ui';
import type {
  ModelDefaultsWire,
  ProviderDraftWire,
  ProviderModelWire,
  ProviderWire,
} from '../protocol/workspace';

export type ProviderView = Codroid.ModelProviderView;
export type ProviderDraftView = Codroid.ProviderDraftView;
export type ProviderModelView = Codroid.ProviderModelView;
export type ModelDefaultsView = {
  defaultModel: string;
  fastModel: string;
};

export function mapProviderModel(model: ProviderModelWire): ProviderModelView {
  return {
    id: model.id,
    contextWindow: model.context_window,
    maxOutputTokens: model.max_output_tokens,
    supportsTools: model.supports_tools,
    supportsReasoning: model.supports_reasoning,
    supportsVision: model.supports_vision,
    supportsVideo: model.supports_video,
    supportsPdf: model.supports_pdf,
    supportsStructuredOutput: model.supports_structured_output,
    supportsWebSearch: model.supports_web_search,
    supportsSystemMessages: model.supports_system_messages,
    reasoningLevels: model.reasoning_levels,
    enabled: model.enabled,
  };
}

export function providerModelToWire(model: ProviderModelView): ProviderModelWire {
  return {
    id: model.id.trim(),
    context_window: model.contextWindow,
    max_output_tokens: model.maxOutputTokens,
    supports_tools: model.supportsTools,
    supports_reasoning:
      model.supportsReasoning || model.reasoningLevels.length > 0,
    supports_vision: model.supportsVision,
    supports_video: model.supportsVideo,
    supports_pdf: model.supportsPdf,
    supports_structured_output: model.supportsStructuredOutput,
    supports_web_search: model.supportsWebSearch,
    supports_system_messages: model.supportsSystemMessages,
    reasoning_levels: model.reasoningLevels,
    enabled: model.enabled,
  };
}

export function mapProvider(provider: ProviderWire): ProviderView {
  return {
    id: provider.id,
    name: provider.name,
    api: provider.api,
    baseUrl: provider.base_url,
    apiKey: '',
    enabled: provider.enabled,
    models: provider.models.map(mapProviderModel),
  };
}

export function draftToWire(draft: ProviderDraftView): ProviderDraftWire {
  return {
    id: draft.id ?? null,
    name: draft.name.trim(),
    api: draft.api,
    base_url: draft.baseUrl.trim(),
    api_key: draft.apiKey ?? '',
    enabled: draft.enabled,
    models: draft.models.map(providerModelToWire),
  };
}

export function providerToDraft(provider: ProviderView): ProviderDraftView {
  return {
    id: provider.id,
    name: provider.name,
    api: provider.api,
    baseUrl: provider.baseUrl,
    apiKey: '',
    enabled: provider.enabled,
    models: provider.models,
  };
}

/** `provider/model` → 下拉值；空引用返回空串。 */
export function toModelValue(
  reference: { provider: string; model: string } | null | undefined,
): string {
  return reference ? `${reference.provider}/${reference.model}` : '';
}

export function toModelRef(
  value: string,
): { provider: string; model: string } | null {
  const index = value.indexOf('/');
  if (index <= 0 || index === value.length - 1) return null;
  return {
    provider: value.slice(0, index),
    model: value.slice(index + 1),
  };
}

export function mapDefaults(defaults: ModelDefaultsWire): ModelDefaultsView {
  return {
    defaultModel: toModelValue(defaults.default_model),
    fastModel: toModelValue(defaults.fast_model),
  };
}

export function defaultsToWire(
  defaults: ModelDefaultsView,
): ModelDefaultsWire {
  return {
    default_model: toModelRef(defaults.defaultModel),
    fast_model: toModelRef(defaults.fastModel),
  };
}

/** 预设模型的默认能力。 */
export function defaultModelView(id: string): ProviderModelView {
  return {
    id,
    contextWindow: 128_000,
    maxOutputTokens: 8_192,
    supportsTools: true,
    supportsReasoning: false,
    supportsVision: false,
    supportsVideo: false,
    supportsPdf: false,
    supportsStructuredOutput: false,
    supportsWebSearch: false,
    supportsSystemMessages: false,
    reasoningLevels: [],
    enabled: true,
  };
}

export interface ProviderPreset {
  id: string;
  name: string;
  hint: { zh: string; en: string };
  api: Codroid.ModelApiView;
  baseUrl: string;
  models: string[];
}

export const PROVIDER_PRESETS: ProviderPreset[] = [
  {
    id: 'opencode-chat',
    name: 'OpenCode (Chat)',
    hint: {
      zh: 'OpenAI Chat Completions 兼容通道',
      en: 'OpenAI Chat Completions compatible endpoint',
    },
    api: 'chat',
    baseUrl: 'https://opencode.ai/zen/go/v1',
    models: ['deepseek-v4.1-flash'],
  },
  {
    id: 'opencode-responses',
    name: 'OpenCode (Responses)',
    hint: {
      zh: 'OpenAI Responses 兼容通道',
      en: 'OpenAI Responses compatible endpoint',
    },
    api: 'responses',
    baseUrl: 'https://opencode.ai/zen/go/v1',
    models: ['gpt-5', 'gpt-5-mini'],
  },
  {
    id: 'opencode-anthropic',
    name: 'OpenCode (Anthropic)',
    hint: {
      zh: 'Anthropic Messages 兼容通道',
      en: 'Anthropic Messages compatible endpoint',
    },
    api: 'anthropic',
    baseUrl: 'https://opencode.ai/zen/go/v1',
    models: ['claude-sonnet-4-5', 'claude-haiku-4-5'],
  },
  {
    id: 'deepseek',
    name: 'DeepSeek',
    hint: {
      zh: 'Anthropic Messages 兼容入口',
      en: 'Anthropic Messages compatible endpoint',
    },
    api: 'anthropic',
    baseUrl: 'https://api.deepseek.com/anthropic',
    models: ['deepseek-chat', 'deepseek-reasoner'],
  },
];

export function draftFromPreset(preset: ProviderPreset): ProviderDraftView {
  return {
    name: preset.name,
    api: preset.api,
    baseUrl: preset.baseUrl,
    apiKey: '',
    enabled: true,
    models: preset.models.map(defaultModelView),
  };
}

export function emptyDraft(): ProviderDraftView {
  return {
    name: '',
    api: 'chat',
    baseUrl: '',
    apiKey: '',
    enabled: true,
    models: [],
  };
}
