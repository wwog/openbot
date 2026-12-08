// 主进程只负责窗口、生命周期和把服务端地址转发给渲染层。
// 不负责协议调用、消息状态、审批或任何 Bot 业务判断；这些全在 Rust server 与应用层。

import { resolve } from 'node:path';
import { app, BrowserWindow, ipcMain, shell } from 'electron';

const rendererHtml = resolve(__dirname, '..', 'renderer', 'index.html');
const preloadScript = resolve(__dirname, '..', 'preload', 'index.js');
const devUrl = process.env.OPENBOT_RENDERER_URL ?? 'http://127.0.0.1:3000';
const isDev = process.env.NODE_ENV === 'development';

let mainWindow: BrowserWindow | null = null;

function createWindow(): void {
  const isMac = process.platform === 'darwin';
  mainWindow = new BrowserWindow({
    width: 1180,
    height: 780,
    minWidth: 360,
    minHeight: 520,
    title: 'OpenBot',
    backgroundColor: '#ffffff',
    // 去掉窗口标题栏：macOS 保留交通灯（内容顶到最上面），其他平台完全无边框。
    // 拖拽靠渲染层的顶部拖拽区（AppShell / SidebarFrame 的 `-webkit-app-region`）。
    ...(isMac ? { titleBarStyle: 'hidden' as const } : { frame: false }),
    webPreferences: {
      preload: preloadScript,
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: false,
    },
  });

  mainWindow.on('closed', () => {
    mainWindow = null;
  });

  // 外链交给系统浏览器，不在应用内打开不可信页面。
  mainWindow.webContents.setWindowOpenHandler(({ url }) => {
    if (url.startsWith('https://')) void shell.openExternal(url);
    return { action: 'deny' };
  });

  if (isDev) {
    void mainWindow.loadURL(devUrl);
  } else {
    void mainWindow.loadFile(rendererHtml);
  }
}

// 唯一的 IPC：只暴露渲染层连接本地 Rust server 所需的地址，零业务语义。
ipcMain.handle('openbot:server-config', () => ({
  apiBase: process.env.OPENBOT_API_BASE ?? 'http://127.0.0.1:8787',
}));

void app.whenReady().then(() => {
  createWindow();
  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) createWindow();
  });
});

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') app.quit();
});
