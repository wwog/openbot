// 有界等待渲染层 dev server；60 次 × 250ms 后仍不可用就失败，不留悬挂循环。

const url = process.env.OPENBOT_RENDERER_URL ?? 'http://127.0.0.1:3000';
const attempts = 60;

for (let i = 0; i < attempts; i += 1) {
  try {
    const response = await fetch(url);
    if (response.ok) {
      console.log(`renderer ready: ${url}`);
      process.exit(0);
    }
  } catch {
    // dev server 尚未监听；继续有界重试。
  }
  await new Promise((done) => setTimeout(done, 250));
}

console.error(`renderer dev server did not become ready within ${attempts * 250}ms: ${url}`);
process.exit(1);
