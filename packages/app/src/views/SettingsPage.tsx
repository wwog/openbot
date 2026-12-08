// 设置页：外观 / 模型 / 归档 / 调试 / 关于，与 Codroid 旧版保持一致。
// 只渲染上层传入的数据；模型表单的数据层在 useModelSettings。
// 语言与外观由 useUiPreferences 控制，切换后整棵子树立即重渲染。

import { Codroid } from '@openbot/ui';
import type { ModelSettingsState } from '../hooks/useModelSettings';
import type { UiPreferencesState } from '../hooks/useUiPreferences';
import { ModelSettingsPage } from './ModelSettingsPage';

export type SettingsSection =
  | 'appearance'
  | 'models'
  | 'archived'
  | 'debug'
  | 'about';

/** 设置页需要的供应商字段；只读展示，密钥值不在其中。 */
export interface ProviderInfo {
  provider: string;
  model: string;
  protocol: string;
  base_url: string;
  api_key_configured: boolean;
  workspace: string;
  agent: string;
}

export interface ArchivedItem {
  id: string;
  title: string;
  updatedAt: number;
  projectId?: string | null;
  projectName?: string;
}

export interface SettingsPageProps {
  section: SettingsSection;
  apiBase: string;
  connected: boolean;
  error: string | null;
  botCount: number;
  projectCount: number;
  sessionCount: number;
  archivedCount: number;
  archived: ArchivedItem[];
  projects: Array<{ id: string; name: string }>;
  preferences: UiPreferencesState;
  modelState: ModelSettingsState;
  info: ProviderInfo | null;
  infoLoading: boolean;
  infoError: string | null;
  onReloadInfo: () => void;
}

export function SettingsPage(props: SettingsPageProps) {
  const { t } = Codroid.useI18n();

  if (props.section === 'appearance') {
    return (
      <Codroid.SettingsPage title={t('settings.appearance')}>
        <Codroid.AppearanceSettings
          value={props.preferences.appearance}
          onChange={props.preferences.setAppearance}
        />
        <Codroid.LanguageSettings
          value={props.preferences.locale}
          onChange={props.preferences.setLocale}
        />
      </Codroid.SettingsPage>
    );
  }

  if (props.section === 'models') {
    return <ModelSettingsPage state={props.modelState} />;
  }

  if (props.section === 'archived') {
    return (
      <Codroid.ArchivedChatsView
        items={props.archived}
        projects={props.projects}
        loading={false}
      />
    );
  }

  if (props.section === 'debug') {
    return <DebugSettings {...props} />;
  }

  return <AboutSettings {...props} />;
}

function DebugSettings(props: SettingsPageProps) {
  const { t } = Codroid.useI18n();
  return (
    <Codroid.SettingsPage
      title={t('settings.debug')}
      actions={
        <Codroid.Button tone="secondary" onClick={props.onReloadInfo}>
          {t('common.retry')}
        </Codroid.Button>
      }
    >
      <Codroid.SettingsGroup label={t('settings.connection')}>
        <Codroid.SettingsRow
          label={t('settings.httpAddress')}
          value={props.apiBase}
          chevron={false}
        />
        <Codroid.SettingsRow
          label={t('settings.events')}
          value={props.connected ? t('settings.connected') : t('settings.disconnected')}
          chevron={false}
        />
        {props.error ? (
          <Codroid.SettingsRow
            label={t('settings.lastError')}
            value={props.error}
            chevron={false}
          />
        ) : null}
      </Codroid.SettingsGroup>

      {props.infoLoading && !props.info ? (
        <Codroid.SettingsGroup label={t('settings.server')}>
          <Codroid.SettingsRow
            label={t('common.status')}
            value={t('common.loading')}
            chevron={false}
          />
        </Codroid.SettingsGroup>
      ) : null}

      {props.infoError ? (
        <Codroid.SettingsGroup label={t('settings.server')}>
          <Codroid.SettingsRow
            label={t('settings.lastError')}
            value={props.infoError}
            chevron={false}
          />
        </Codroid.SettingsGroup>
      ) : null}

      {props.info ? (
        <Codroid.SettingsGroup label={t('settings.server')}>
          <Codroid.SettingsRow
            label={t('common.model')}
            value={`${props.info.provider}/${props.info.model}`}
            chevron={false}
          />
          <Codroid.SettingsRow
            label={t('settings.protocol')}
            value={props.info.protocol}
            chevron={false}
          />
          <Codroid.SettingsRow
            label={t('settings.workspace')}
            value={props.info.workspace}
            chevron={false}
          />
          <Codroid.SettingsRow
            label={t('settings.agent')}
            value={props.info.agent}
            chevron={false}
          />
        </Codroid.SettingsGroup>
      ) : null}
    </Codroid.SettingsPage>
  );
}

function AboutSettings(props: SettingsPageProps) {
  const { t, locale } = Codroid.useI18n();
  const summary =
    locale === 'en'
      ? `${props.botCount} bots · ${props.projectCount} projects · ${props.sessionCount} sessions`
      : `${props.botCount} 个机器人 · ${props.projectCount} 个项目 · ${props.sessionCount} 个会话`;
  return (
    <Codroid.SettingsPage title={t('settings.about')}>
      <Codroid.SettingsGroup label={t('settings.appGroup')}>
        <Codroid.SettingsRow
          label={t('common.version')}
          value={props.info?.agent ?? t('settings.devBuild')}
          chevron={false}
        />
        <Codroid.SettingsRow
          label={t('settings.workspace')}
          value={summary}
          chevron={false}
        />
        <Codroid.SettingsRow
          label={t('settings.archivedChats')}
          value={String(props.archivedCount)}
          chevron={false}
        />
      </Codroid.SettingsGroup>
    </Codroid.SettingsPage>
  );
}
