// 预加载层是渲染进程唯一的宿主能力白名单。
// 只暴露「读取服务端地址」，不暴露 ipcRenderer 通用通道，避免渲染层承载协议细节。

import { contextBridge, ipcRenderer } from 'electron';

export interface ServerConfig {
  apiBase: string;
}

const bridge = Object.freeze({
  getServerConfig: (): Promise<ServerConfig> =>
    ipcRenderer.invoke('openbot:server-config') as Promise<ServerConfig>,
  platform: process.platform as string,
});

declare global {
  interface Window {
    openbot: typeof bridge;
  }
}

if (process.contextIsolated) {
  contextBridge.exposeInMainWorld('openbot', bridge);
} else {
  window.openbot = bridge;
}
