// 设置页：显示当前网关地址与工作区统计，并给出连接状态。
// 这一版只读；端点修改仍由桌面壳的启动参数负责。
// 不含模型/供应商配置（后续切片）。

import { Codroid } from '@openbot/ui';

export interface SettingsPageProps {
  apiBase: string;
  connected: boolean;
  error: string | null;
  botCount: number;
  projectCount: number;
  sessionCount: number;
}

export function SettingsPage(props: SettingsPageProps) {
  return (
    <div className="ob-page">
      <header className="ob-pageHead">
        <div className="ob-pageTitles">
          <h1>设置</h1>
          <p className="ob-pagePath">OpenBot 工作区</p>
        </div>
      </header>

      <div className="ob-pageBody">
        <Codroid.SectionHeader title="连接" />
        <dl className="ob-settingsList">
          <div>
            <dt>网关地址</dt>
            <dd>
              <code>{props.apiBase}</code>
            </dd>
          </div>
          <div>
            <dt>事件流</dt>
            <dd>{props.connected ? '已连接' : '未连接'}</dd>
          </div>
          {props.error ? (
            <div>
              <dt>最近错误</dt>
              <dd className="ob-dangerText">{props.error}</dd>
            </div>
          ) : null}
        </dl>

        <Codroid.SectionHeader title="工作区" />
        <dl className="ob-settingsList">
          <div>
            <dt>机器人</dt>
            <dd>{props.botCount}</dd>
          </div>
          <div>
            <dt>项目</dt>
            <dd>{props.projectCount}</dd>
          </div>
          <div>
            <dt>会话</dt>
            <dd>{props.sessionCount}</dd>
          </div>
        </dl>
      </div>
    </div>
  );
}
