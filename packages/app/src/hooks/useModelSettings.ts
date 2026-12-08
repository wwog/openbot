// 模型设置的数据层：供应商、可用模型与默认/快速模型的读写。
// 不持有表单草稿；选中、防抖保存与弹层属于 ModelSettingsPage。

import { useCallback, useEffect, useMemo, useState } from 'react';
import type { WorkspaceClient } from '../protocol/workspace';
import {
  defaultsToWire,
  mapDefaults,
  mapProvider,
  mapProviderModel,
  draftToWire,
  type ModelDefaultsView,
  type ProviderDraftView,
  type ProviderModelView,
  type ProviderView,
} from '../domain/providers';

function messageOf(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

export interface ModelSettingsState {
  providers: ProviderView[];
  choices: Array<{ value: string; label: string }>;
  defaults: ModelDefaultsView;
  loading: boolean;
  error: string | null;
  saving: boolean;
  discovering: boolean;
  defaultsBusy: boolean;
  reload: () => Promise<void>;
  saveProvider: (draft: ProviderDraftView) => Promise<ProviderView>;
  deleteProvider: (providerId: string) => Promise<void>;
  saveDefaults: (defaults: ModelDefaultsView) => Promise<boolean>;
  discover: (draft: ProviderDraftView) => Promise<ProviderModelView[]>;
  test: (
    draft: ProviderDraftView,
    model: string,
  ) => Promise<{ ok: boolean; error?: string }>;
}

export function useModelSettings(client: WorkspaceClient | null): ModelSettingsState {
  const [providers, setProviders] = useState<ProviderView[]>([]);
  const [rawChoices, setRawChoices] = useState<
    Array<{ provider: string; model: string }>
  >([]);
  const [defaults, setDefaults] = useState<ModelDefaultsView>({
    defaultModel: '',
    fastModel: '',
  });
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [discovering, setDiscovering] = useState(false);
  const [defaultsBusy, setDefaultsBusy] = useState(false);

  const reload = useCallback(async () => {
    if (!client) {
      setLoading(false);
      return;
    }
    setLoading(true);
    try {
      const [nextProviders, nextChoices, nextDefaults] = await Promise.all([
        client.listProviders(),
        client.listModels(),
        client.getModelDefaults(),
      ]);
      setProviders(nextProviders.map(mapProvider));
      setRawChoices(nextChoices);
      setDefaults(mapDefaults(nextDefaults));
      setError(null);
    } catch (cause) {
      setError(messageOf(cause));
    } finally {
      setLoading(false);
    }
  }, [client]);

  useEffect(() => {
    void reload();
  }, [reload]);

  const choices = useMemo(
    () =>
      rawChoices.map((choice) => ({
        value: `${choice.provider}/${choice.model}`,
        label: `${choice.provider}/${choice.model}`,
      })),
    [rawChoices],
  );

  const saveProvider = useCallback(
    async (draft: ProviderDraftView) => {
      if (!client) throw new Error('网关未连接');
      setSaving(true);
      try {
        const saved = mapProvider(await client.saveProvider(draftToWire(draft)));
        setProviders((current) => {
          const index = current.findIndex((provider) => provider.id === saved.id);
          if (index === -1) return [...current, saved];
          const next = current.slice();
          next[index] = saved;
          return next;
        });
        setRawChoices(await client.listModels());
        setError(null);
        return saved;
      } catch (cause) {
        setError(messageOf(cause));
        throw cause;
      } finally {
        setSaving(false);
      }
    },
    [client],
  );

  const deleteProvider = useCallback(
    async (providerId: string) => {
      if (!client) return;
      try {
        await client.deleteProvider(providerId);
        setProviders((current) =>
          current.filter((provider) => provider.id !== providerId),
        );
        setRawChoices(await client.listModels());
        setDefaults((current) => ({
          defaultModel: current.defaultModel.startsWith(`${providerId}/`)
            ? ''
            : current.defaultModel,
          fastModel: current.fastModel.startsWith(`${providerId}/`)
            ? ''
            : current.fastModel,
        }));
        setError(null);
      } catch (cause) {
        setError(messageOf(cause));
      }
    },
    [client],
  );

  const saveDefaults = useCallback(
    async (next: ModelDefaultsView) => {
      if (!client) return false;
      const previous = defaults;
      setDefaults(next);
      setDefaultsBusy(true);
      try {
        const saved = await client.saveModelDefaults(defaultsToWire(next));
        setDefaults(mapDefaults(saved));
        setError(null);
        return true;
      } catch (cause) {
        setDefaults(previous);
        setError(messageOf(cause));
        return false;
      } finally {
        setDefaultsBusy(false);
      }
    },
    [client, defaults],
  );

  const discover = useCallback(
    async (draft: ProviderDraftView) => {
      if (!client) return [];
      setDiscovering(true);
      try {
        const result = await client.discoverModels(draftToWire(draft));
        setError(null);
        return result.models.map(mapProviderModel);
      } catch (cause) {
        setError(messageOf(cause));
        throw cause;
      } finally {
        setDiscovering(false);
      }
    },
    [client],
  );

  const test = useCallback(
    async (draft: ProviderDraftView, model: string) => {
      if (!client) return { ok: false, error: '网关未连接' };
      try {
        return await client.testModel(draftToWire(draft), model);
      } catch (cause) {
        return { ok: false, error: messageOf(cause) };
      }
    },
    [client],
  );

  return {
    providers,
    choices,
    defaults,
    loading,
    error,
    saving,
    discovering,
    defaultsBusy,
    reload,
    saveProvider,
    deleteProvider,
    saveDefaults,
    discover,
    test,
  };
}
