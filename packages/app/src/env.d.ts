// Electron preload 暴露的唯一宿主能力；浏览器/Storybook 环境下不存在。

export interface ServerConfig {
  apiBase: string;
}

declare global {
  interface Window {
    openbot?: {
      getServerConfig(): Promise<ServerConfig>;
      platform: string;
    };
  }
}

export {};
