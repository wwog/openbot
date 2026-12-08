// 设置页的模型分区：供应商列表 + 直接可编辑表单 + 默认/快速模型。
// 表单草稿在本地，字段变化防抖后自动保存；数据读写由 useModelSettings 负责。
// 不直接调用协议，也不做全局状态。

import { useEffect, useMemo, useRef, useState } from 'react';
import { Codroid } from '@openbot/ui';
import type { ModelSettingsState } from '../hooks/useModelSettings';
import {
  PROVIDER_PRESETS,
  draftFromPreset,
  providerToDraft,
  type ProviderDraftView,
  type ProviderModelView,
  type ProviderView,
} from '../domain/providers';

export interface ModelSettingsPageProps {
  state: ModelSettingsState;
}

function mergeModels(
  current: ProviderModelView[],
  discovered: ProviderModelView[],
): ProviderModelView[] {
  const result = current.slice();
  for (const model of discovered) {
    const index = result.findIndex((item) => item.id === model.id);
    if (index === -1) {
      result.push(model);
    } else {
      result[index] = { ...result[index], ...model };
    }
  }
  return result;
}

export function ModelSettingsPage({ state }: ModelSettingsPageProps) {
  const { t, locale } = Codroid.useI18n();
  const [draft, setDraft] = useState<ProviderDraftView | null>(null);
  const [presetsOpen, setPresetsOpen] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const lastSaved = useRef<string | null>(null);
  const selection = useRef(0);

  const notify = (text: string) => {
    setNotice(text);
    window.setTimeout(() => setNotice(null), 2500);
  };

  const seedDraft = (provider: ProviderView) => {
    const next = providerToDraft(provider);
    selection.current += 1;
    setDraft(next);
    lastSaved.current = JSON.stringify(next);
  };

  // 首次进入或删除后：默认打开第一个供应商。
  useEffect(() => {
    if (draft || state.providers.length === 0 || state.loading) return;
    seedDraft(state.providers[0]);
  }, [draft, state.providers, state.loading]);

  const persist = (value: ProviderDraftView, snapshot: string) => {
    const startedAt = selection.current;
    void state
      .saveProvider(value)
      .then((saved) => {
        if (selection.current !== startedAt) {
          // 用户已切走：旧供应商已保存，不能把它的 id 补到新草稿上。
          return;
        }
        const next = value.id === saved.id ? value : { ...value, id: saved.id };
        lastSaved.current = JSON.stringify(next);
        setDraft((current) =>
          current && JSON.stringify(current) === snapshot ? next : current,
        );
      })
      .catch(() => {
        // 错误由 useModelSettings 写进 state.error，这里保留草稿让用户修正。
      });
  };

  const flush = () => {
    if (!draft) return;
    if (!draft.name.trim() || !draft.baseUrl.trim()) return;
    if (!draft.id && !(draft.apiKey ?? '').trim()) return;
    const snapshot = JSON.stringify(draft);
    if (snapshot === lastSaved.current) return;
    persist(draft, snapshot);
  };

  // 编辑即保存：字段/开关/模型列表变化后防抖落库。
  useEffect(() => {
    if (!draft) return undefined;
    if (!draft.name.trim() || !draft.baseUrl.trim()) return undefined;
    if (!draft.id && !(draft.apiKey ?? '').trim()) return undefined;
    const snapshot = JSON.stringify(draft);
    if (snapshot === lastSaved.current) return undefined;
    const timer = window.setTimeout(() => persist(draft, snapshot), 700);
    return () => window.clearTimeout(timer);
  }, [draft]);

  const selectProvider = (provider: ProviderView) => {
    if (provider.id === draft?.id) return;
    flush();
    seedDraft(provider);
  };

  const presetItems = useMemo(
    () =>
      PROVIDER_PRESETS.map((preset) => ({
        id: preset.id,
        name: preset.name,
        hint: locale === 'en' ? preset.hint.en : preset.hint.zh,
        draft: draftFromPreset(preset),
      })),
    [locale],
  );

  return (
    <>
      {notice ? (
        <div className="ob-toast" role="status">
          {notice}
        </div>
      ) : null}
      <Codroid.ModelSettings
        providers={state.providers}
        models={state.choices}
        defaultModel={state.defaults.defaultModel}
        fastModel={state.defaults.fastModel}
        defaultsBusy={state.defaultsBusy}
        onChangeDefaults={(next) => void state.saveDefaults(next)}
        draft={draft}
        error={state.error}
        saving={state.saving}
        discovering={state.discovering}
        onSelectProvider={selectProvider}
        onChangeDraft={setDraft}
        onRefreshModels={(value) => {
          void state
            .discover(value)
            .then((models) => {
              setDraft((current) =>
                current
                  ? { ...current, models: mergeModels(current.models, models) }
                  : current,
              );
              notify(locale === 'en' ? 'Models refreshed' : '模型已刷新');
            })
            .catch(() => undefined);
        }}
        onTestModel={(value, modelId) => state.test(value, modelId)}
        onNotify={notify}
        onDelete={(id) =>
          void state.deleteProvider(id).then(() => setDraft(null))
        }
        onOpenPresets={() => setPresetsOpen(true)}
        presetsOpen={presetsOpen}
        presetItems={presetItems}
        onPickPreset={(item) => {
          selection.current += 1;
          setDraft(item.draft);
          lastSaved.current = null;
          setPresetsOpen(false);
        }}
        onClosePresets={() => setPresetsOpen(false)}
      />
    </>
  );
}
