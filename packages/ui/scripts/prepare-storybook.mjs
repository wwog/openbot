// Storybook 清理输出目录时会批量删除文件；在受限环境里改为整目录重命名。
// 重命名不删除任何内容，旧产物保留在系统临时目录可供核查。

import { existsSync, renameSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const output = resolve(process.cwd(), 'storybook-static');
if (existsSync(output)) {
  const archived = join(tmpdir(), `openbot-storybook-${process.pid}-${Date.now()}`);
  renameSync(output, archived);
  console.log(`archived previous storybook build: ${archived}`);
}
