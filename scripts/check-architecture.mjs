// 架构门禁：组件/Story 一一对应、Hook/测试一一对应、渲染层零协议 IO、主进程零业务。
// 任何一项不满足都以非零退出码拦截；报表同时供 CI 与人工复核。

import { readdirSync, readFileSync, existsSync } from 'node:fs';
import { join } from 'node:path';

const root = process.cwd();
const uiComponents = join(root, 'packages/ui/src/components');
const appSrc = join(root, 'packages/app/src');
const hooksDir = join(appSrc, 'hooks');
const desktopMain = join(root, 'apps/desktop/main');
const desktopPreload = join(root, 'apps/desktop/preload');

const rendererIo = /\b(fetch|EventSource|WebSocket|XMLHttpRequest|ipcRenderer|localStorage|sessionStorage|indexedDB|axios)\s*\(|\/api\/|from\s+['"][^'"]*protocol\//;
const stateMachine = /\b(useReducer|createMachine|useStateMachine|xstate)\b/;
const mainProcessBusiness = /\bipcRenderer\b|\/api\/|@openbot\/|EventSource|from\s+['"][^'"]*protocol\//;
// preload 是唯一合法的 ipcRenderer 使用点；只禁止业务包与协议直连。
const preloadBusiness = /\/api\/|@openbot\/|EventSource|from\s+['"][^'"]*protocol\//;

const violations = [];
const counters = {
  directFetch: 0,
  directEventSource: 0,
  directIpc: 0,
  stateMachines: 0,
  mainProcessBusinessBranches: 0,
};

function filesIn(dir) {
  return existsSync(dir) ? readdirSync(dir, { withFileTypes: true }) : [];
}

function scanText(file, source) {
  const text = readFileSync(file, 'utf8');
  const lines = text.split('\n');
  lines.forEach((line, index) => {
    if (rendererIo.test(line)) {
      const label = `${source}:${index + 1}`;
      violations.push(`${label}: renderer protocol IO -> ${line.trim()}`);
      if (/\bfetch\s*\(/.test(line)) counters.directFetch += 1;
      if (/EventSource/.test(line)) counters.directEventSource += 1;
      if (/ipcRenderer/.test(line)) counters.directIpc += 1;
    }
    if (stateMachine.test(line)) {
      violations.push(`${source}:${index + 1}: state machine in renderer -> ${line.trim()}`);
      counters.stateMachines += 1;
    }
  });
}

const componentDirs = filesIn(uiComponents).filter((entry) => entry.isDirectory());
const componentSet = componentDirs.filter((entry) => existsSync(join(uiComponents, entry.name, 'index.tsx')));
const storySet = componentSet.filter((entry) =>
  filesIn(join(uiComponents, entry.name)).some(
    (file) => file.isFile() && file.name.endsWith('.stories.tsx'),
  ),
);

componentSet.forEach((entry) => {
  scanText(join(uiComponents, entry.name, 'index.tsx'), `ui/${entry.name}`);
});

const rendererViews = [
  join(appSrc, 'App.tsx'),
  ...filesIn(join(appSrc, 'views'))
    .filter((entry) => entry.isFile() && /\.(ts|tsx)$/.test(entry.name))
    .map((entry) => join(appSrc, 'views', entry.name)),
];
rendererViews.forEach((file) => scanText(file, file.replace(root + '/', '')));

[[desktopMain, mainProcessBusiness], [desktopPreload, preloadBusiness]].forEach(
  ([dir, pattern]) => {
    filesIn(dir)
      .filter((entry) => entry.isFile() && /\.(ts|tsx)$/.test(entry.name))
      .forEach((entry) => {
        const file = join(dir, entry.name);
        readFileSync(file, 'utf8')
          .split('\n')
          .forEach((line, index) => {
            if (pattern.test(line)) {
              violations.push(`desktop/${entry.name}:${index + 1}: business logic in shell -> ${line.trim()}`);
              counters.mainProcessBusinessBranches += 1;
            }
          });
      });
  },
);

const hookFiles = filesIn(hooksDir)
  .filter((entry) => entry.isFile() && entry.name.endsWith('.ts') && !entry.name.endsWith('.test.ts'))
  .map((entry) => entry.name);
const testedHooks = hookFiles.filter((name) => {
  const testFile = join(hooksDir, name.replace(/\.ts$/, '.test.ts'));
  return existsSync(testFile) && /\b(it|test)\s*\(/.test(readFileSync(testFile, 'utf8'));
});

componentSet.forEach((entry) => {
  if (!storySet.includes(entry)) violations.push(`ui/${entry.name}: missing Story`);
});
hookFiles.forEach((name) => {
  if (!testedHooks.includes(name)) violations.push(`hooks/${name}: missing executable test`);
});

const report = {
  components: componentSet.length,
  stories: storySet.length,
  storyCoverage: componentSet.length === 0 ? '0%' : `${Math.round((storySet.length / componentSet.length) * 100)}%`,
  hooks: hookFiles.length,
  hookTests: testedHooks.length,
  hookCoverage: hookFiles.length === 0 ? '0%' : `${Math.round((testedHooks.length / hookFiles.length) * 100)}%`,
  rendererBusinessBranches: violations.filter((line) => line.includes('renderer')).length,
  directFetch: counters.directFetch,
  directEventSource: counters.directEventSource,
  directIpc: counters.directIpc,
  stateMachines: counters.stateMachines,
  mainProcessBusinessBranches: counters.mainProcessBusinessBranches,
  violations,
};

console.log(JSON.stringify(report, null, 2));
if (violations.length > 0) {
  console.error(`architecture gate failed: ${violations.length} violation(s)`);
  process.exit(1);
}
console.log('architecture gate passed');
