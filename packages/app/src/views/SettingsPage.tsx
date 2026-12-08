// 设置页：供应商 / 归档 / 关于三个分区。
// 只渲染上层传入的数据，不直接调用协议；分区切换由侧栏与 App 负责。
// 不含编辑表单：供应商由启动环境变量决定，页面只展示当前生效值。

import { Codroid } from '@openbot/ui';

export type SettingsSection = 'providers' | 'archived' | 'about';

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

export interface ArchivedSessionItem {
  id: string;
  title: string;
  detail: string;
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
  archived: ArchivedSessionItem[];
  info: ProviderInfo | null;
  infoLoading: boolean;
  infoError: string | null;
  onReloadInfo: () => void;
}

export function SettingsPage(props: SettingsPageProps) {
  if (props.section === 'providers') {
    return <ProviderSettings {...props} />;
  }
  if (props.section === 'archived') {
    return <ArchivedSettings {...props} />;
  }
  return <AboutSettings {...props} />;
}

function ProviderSettings(props: SettingsPageProps) {
  return (
    <Codroid.SettingsPage
      title="供应商"
      subtitle="当前网关启动时使用的模型供应商；修改需编辑 .env 并重启 openbot-server。"
      actions={
        <Codroid.Button tone="secondary" onClick={props.onReloadInfo}>
          刷新
        </Codroid.Button>
      }
    >
      {props.infoLoading && !props.info ? (
        <Codroid.SettingsGroup label="当前供应商">
          <Codroid.SettingsRow label="状态" value="正在读取…" chevron={false} />
        </Codroid.SettingsGroup>
      ) : null}

      {props.infoError ? (
        <Codroid.SettingsGroup label="读取失败">
          <Codroid.SettingsRow
            label="错误"
            value={props.infoError}
            chevron={false}
          />
        </Codroid.SettingsGroup>
      ) : null}

      {props.info ? (
        <>
          <Codroid.SettingsGroup label="当前供应商">
            <Codroid.SettingsRow
              label="供应商"
              value={props.info.provider}
              chevron={false}
            />
            <Codroid.SettingsRow
              label="模型"
              value={props.info.model}
              chevron={false}
            />
            <Codroid.SettingsRow
              label="协议"
              value={props.info.protocol}
              chevron={false}
            />
            <Codroid.SettingsRow
              label="API 地址"
              value={props.info.base_url}
              chevron={false}
            />
            <Codroid.SettingsRow
              label="API Key"
              value={props.info.api_key_configured ? '已配置' : '未配置'}
              chevron={false}
            />
            <Codroid.SettingsRow
              label="Agent"
              value={props.info.agent}
              chevron={false}
            />
          </Codroid.SettingsGroup>

          <Codroid.SettingsGroup label="生效方式">
            <Codroid.SettingsRow
              label="工作目录"
              value={props.info.workspace}
              chevron={false}
            />
            <Codroid.SettingsRow
              label="网关地址"
              value={props.apiBase}
              chevron={false}
            />
          </Codroid.SettingsGroup>
        </>
      ) : null}
    </Codroid.SettingsPage>
  );
}

function ArchivedSettings(props: SettingsPageProps) {
  return (
    <Codroid.SettingsPage
      title="归档"
      subtitle="已归档的会话不会出现在机器人或项目列表中。"
    >
      {props.archived.length === 0 ? (
        <Codroid.EmptyState
          compact
          title="暂无归档会话"
          description="子代理结束后的会话会归档到这里，保留记录但不占用列表。"
        />
      ) : (
        <Codroid.SettingsGroup label={`已归档 ${props.archived.length}`}>
          {props.archived.map((item) => (
            <Codroid.SettingsRow
              key={item.id}
              label={item.title}
              detail={item.detail}
              value="已归档"
              chevron={false}
            />
          ))}
        </Codroid.SettingsGroup>
      )}
    </Codroid.SettingsPage>
  );
}

function AboutSettings(props: SettingsPageProps) {
  return (
    <Codroid.SettingsPage title="关于" subtitle="OpenBot 工作区">
      <Codroid.SettingsGroup label="连接">
        <Codroid.SettingsRow
          label="网关地址"
          value={props.apiBase}
          chevron={false}
        />
        <Codroid.SettingsRow
          label="事件流"
          value={props.connected ? '已连接' : '未连接'}
          chevron={false}
        />
        {props.error ? (
          <Codroid.SettingsRow
            label="最近错误"
            value={props.error}
            chevron={false}
          />
        ) : null}
      </Codroid.SettingsGroup>

      <Codroid.SettingsGroup label="工作区">
        <Codroid.SettingsRow
          label="机器人"
          value={String(props.botCount)}
          chevron={false}
        />
        <Codroid.SettingsRow
          label="项目"
          value={String(props.projectCount)}
          chevron={false}
        />
        <Codroid.SettingsRow
          label="会话"
          value={String(props.sessionCount)}
          chevron={false}
        />
        <Codroid.SettingsRow
          label="归档"
          value={String(props.archivedCount)}
          chevron={false}
        />
      </Codroid.SettingsGroup>
    </Codroid.SettingsPage>
  );
}
