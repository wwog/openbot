// 应用配置协议：config.json 的 camelCase 形状与模型切换请求。
// 只负责 HTTP 形状，不做 UI 投影；设置页/机器人页通过 WorkspaceClient 使用。
// 供应商与默认模型类型已在 workspace.ts，避免两套字段漂移。

import type { AgentRefWire, ModelRefWire } from './workspace';

export type { ProviderModelWire, ProviderWire, ProviderDraftWire } from './workspace';
export type { ModelRefWire, ModelDefaultsWire, ModelChoiceWire } from './workspace';

export interface AgentConfigWire {
  id: string;
  version: number;
  /** 系统提示词原文；空串表示沿用运行时默认。 */
  systemPrompt: string;
  tools: string[];
  approval: 'never' | 'on_risk' | 'always';
}

export interface LimitsConfigWire {
  maxSteps: number;
  maxToolCalls: number;
  turnTimeoutMs: number;
  maxOutputTokens: number;
  maxSpawnDepth: number;
}

export interface SecurityConfigWire {
  sandbox: 'read_only' | 'workspace_write' | 'danger_full_access';
  network: boolean;
  networkAllow: string[];
  writableRoots: string[];
  unreadableGlobs: string[];
  maxProcesses: number;
  maxMemoryMb: number;
  cpuSeconds: number;
}

export interface SkillsConfigWire {
  roots: string[];
  allow: string[];
  maxIndexChars: number;
}

export interface CodeModeConfigWire {
  enabled: boolean;
  tools: string[];
}

export interface A2aConfigWire {
  rateLimit: number;
  rateWindowMs: number;
}

/** 与 $OPENBOT_DATA_DIR/config.json 1:1；保存后 bind/workspace 需重启才生效。 */
export interface AppConfigWire {
  bind: string;
  dataDir: string;
  workspace: string;
  agent: AgentConfigWire;
  limits: LimitsConfigWire;
  security: SecurityConfigWire;
  mcp: Array<{
    name: string;
    command: string;
    args: string[];
    env: Record<string, string>;
    envFromParent: string[];
    cwd?: string | null;
  }>;
  skills: SkillsConfigWire;
  codeMode: CodeModeConfigWire;
  a2a: A2aConfigWire;
}

/** 新会话创建后返回的模型引用；与 SessionInfoWire.model 相同。 */
export type SessionModelWire = ModelRefWire;

/** 会话创建输入里的 agent 引用只用于兼容旧调用。 */
export type { AgentRefWire };
