// 浏览器证据：真实渲染层 1440/375 两档截图 + RouteStack 100 次入栈/出栈帧采样。
// 使用 CDP（Node 内置 WebSocket），不引入浏览器自动化依赖。
// headless 环境的 rAF 只作相对回归基线，不能等同真实设备的 60fps 证明。

import { spawn } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { extname, resolve } from 'node:path';

const CHROME = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
const PORT = 9333;
const EVIDENCE = resolve(process.cwd(), 'artifacts/evidence');
const STORYBOOK = 'http://127.0.0.1:8765/iframe.html?id=components-routestack--two-levels&viewMode=story';
const RENDERER = 'http://127.0.0.1:8766/index.html';
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.png': 'image/png',
  '.svg': 'image/svg+xml',
};

// 静态服务随脚本同生命周期，避免外部 shell 退出后端口消失。
function staticServer(dir, port) {
  const root = resolve(dir);
  const server = createServer(async (request, response) => {
    try {
      const path = decodeURIComponent(new URL(request.url, 'http://127.0.0.1').pathname);
      const file = resolve(root, `.${path === '/' ? '/index.html' : path}`);
      if (!file.startsWith(root)) {
        response.writeHead(403).end();
        return;
      }
      const body = await readFile(file);
      response.writeHead(200, { 'content-type': MIME[extname(file)] ?? 'application/octet-stream' });
      response.end(body);
    } catch {
      response.writeHead(404).end('not found');
    }
  });
  return new Promise((done) => server.listen(port, '127.0.0.1', () => done(server)));
}

mkdirSync(EVIDENCE, { recursive: true });

const chrome = spawn(
  CHROME,
  [
    '--headless=new',
    '--disable-gpu',
    '--no-sandbox',
    '--hide-scrollbars',
    '--disable-background-timer-throttling',
    '--disable-renderer-backgrounding',
    `--remote-debugging-port=${PORT}`,
    '--user-data-dir=/tmp/openbot-cdp-profile',
    'about:blank',
  ],
  { stdio: 'ignore' },
);

let ws;
let seq = 0;
const pending = new Map();

function send(method, params = {}) {
  return new Promise((done, reject) => {
    const id = ++seq;
    pending.set(id, { done, reject });
    ws.send(JSON.stringify({ id, method, params }));
  });
}

async function connect() {
  for (let i = 0; i < 60; i += 1) {
    try {
      const version = await fetch(`http://127.0.0.1:${PORT}/json/version`);
      if (version.ok) break;
    } catch {
      // devtools 尚未监听。
    }
    await sleep(200);
  }
  const targets = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
  const page = targets.find((target) => target.type === 'page');
  if (!page) throw new Error('no page target');
  ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((done, reject) => {
    ws.onopen = done;
    ws.onerror = reject;
  });
  ws.onmessage = (event) => {
    const message = JSON.parse(event.data);
    const waiter = pending.get(message.id);
    if (!waiter) return;
    pending.delete(message.id);
    if (message.error) waiter.reject(new Error(message.error.message));
    else waiter.done(message.result);
  };
  await send('Page.enable');
}

async function screenshot(width, height, name) {
  await send('Emulation.setDeviceMetricsOverride', {
    width,
    height,
    deviceScaleFactor: 1,
    mobile: width <= 720,
  });
  await send('Page.navigate', { url: RENDERER });
  await sleep(1200);
  const shot = await send('Page.captureScreenshot', { format: 'png' });
  const file = resolve(EVIDENCE, name);
  writeFileSync(file, Buffer.from(shot.data, 'base64'));
  return file;
}

async function captureCompactRoot() {
  await send('Runtime.evaluate', {
    expression: `document.querySelector('.ob-back')?.click();`,
  });
  await sleep(400);
  const layout = await send('Runtime.evaluate', {
    expression: `(function () {
      const pick = (selector) => {
        const el = document.querySelector(selector);
        if (!el) return null;
        const rect = el.getBoundingClientRect();
        const css = getComputedStyle(el);
        return {
          top: Math.round(rect.top), height: Math.round(rect.height),
          width: Math.round(rect.width), position: css.position,
          flex: css.flex, heightCss: css.height, radius: css.borderRadius,
        };
      };
      return {
        root: pick('.ob-root'), shell: pick('.ob-shell'), main: pick('.ob-main'),
        stack: pick('.ob-stack'), frame: pick('.ob-frame'),
        body: pick('.ob-frame__body'), sidebar: pick('.ob-sidebar'),
      };
    })()`,
    returnByValue: true,
  });
  const shot = await send('Page.captureScreenshot', { format: 'png' });
  const file = resolve(EVIDENCE, 'openbot-375-root.png');
  writeFileSync(file, Buffer.from(shot.data, 'base64'));
  return { file, layout: layout.result?.value ?? null };
}

const measurement = `(async () => {
  const stack = document.querySelector('.ob-stack');
  if (!stack) return { error: 'no .ob-stack in story' };
  const samples = [];
  let running = true;
  let last = performance.now();
  function tick(now) {
    samples.push(now - last);
    last = now;
    if (running) requestAnimationFrame(tick);
  }
  requestAnimationFrame(tick);
  for (let i = 0; i < 100; i += 1) {
    const frame = document.createElement('div');
    frame.className = 'ob-frame';
    frame.setAttribute('data-top', 'true');
    frame.style.setProperty('--ob-x', '0px');
    frame.style.setProperty('--ob-opacity', '1');
    frame.textContent = 'frame ' + i;
    stack.appendChild(frame);
    await new Promise((done) => setTimeout(done, 20));
    frame.setAttribute('data-exiting', 'true');
    await new Promise((done) => setTimeout(done, 20));
    frame.remove();
  }
  running = false;
  await new Promise((done) => setTimeout(done, 60));
  const valid = samples.slice(2).filter((value) => value > 0 && value < 1000).sort((a, b) => a - b);
  const at = (q) => valid.length ? valid[Math.min(valid.length - 1, Math.floor(valid.length * q))] : 0;
  return {
    iterations: 100,
    frames: valid.length,
    p50: Number(at(0.5).toFixed(2)),
    p99: Number(at(0.99).toFixed(2)),
    max: Number((valid.at(-1) ?? 0).toFixed(2)),
    framesOver16_7ms: valid.filter((value) => value > 16.7).length,
    framesOver33_4ms: valid.filter((value) => value > 33.4).length,
    framesOver50ms: valid.filter((value) => value > 50).length,
  };
})()`;

async function measure() {
  await send('Emulation.setDeviceMetricsOverride', {
    width: 1440,
    height: 900,
    deviceScaleFactor: 1,
    mobile: false,
  });
  await send('Page.navigate', { url: RENDERER });
  await sleep(1500);
  const result = await send('Runtime.evaluate', {
    expression: measurement,
    awaitPromise: true,
    returnByValue: true,
  });
  return result.result?.value ?? { error: 'no value returned' };
}

let servers = [];
try {
  servers = await Promise.all([
    staticServer('apps/desktop/app/renderer', 8766),
    staticServer('packages/ui/storybook-static', 8765),
  ]);
  await connect();
  const wide = await screenshot(1440, 900, 'openbot-1440.png');
  const narrow = await screenshot(375, 812, 'openbot-375.png');
  const compactRoot = await captureCompactRoot();
  const trace = await measure();
  const report = {
    environment: 'Chrome headless (--disable-gpu), CDP',
    screenshots: [wide, narrow, compactRoot.file],
    compactRootLayout: compactRoot.layout,
    widths: [1440, 375],
    trace,
    caveat: 'headless rAF 是相对回归基线，不代表真实设备合成器帧率',
  };
  writeFileSync(resolve(EVIDENCE, 'route-stack-trace.json'), JSON.stringify(report, null, 2));
  console.log(JSON.stringify(report, null, 2));
} finally {
  if (ws) ws.close();
  servers.forEach((server) => server.close());
  chrome.kill('SIGTERM');
}
