# OpenBot

Actor 编排的 Rust Agent SDK：模型协议复用 grok-build，工具对齐 codex，事件日志是唯一真相，附带最小 Web UI。

- 目标架构：[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- 实现进度与已知限制：[docs/roadmap.md](docs/roadmap.md)

## 当前能力（M0 + M1）

- `openbot-core`：Session/Turn/Agent 类型、turn 状态机、durable 事件、审批策略。
- `openbot-model` / `openbot-model-grok`：Chat Completions / Responses / Anthropic Messages 协议层。
- `openbot-store`：每 session append-only JSONL、seq 校验、崩溃后尾部半条恢复、目录记录。
- `openbot-tools`：`shell`、`apply_patch`，含超时、panic 隔离、输出截断与路径边界。
- `openbot-actors`：Supervisor、AgentActor、SessionActor、SessionWriter、TurnWorker；审批、取消、队列、恢复、重试。
- `openbot-gateway`：HTTP + SSE + 最小 UI；`id=seq`、`Last-Event-ID` 重连、lagged 断开回放。
- `openbot-server`：组合根与可执行入口。
- `openbot-testkit`：脚本化模型流（含挂起、错误、panic）。

## 快速开始

```bash
cp .env.example .env   # 或直接设置 DEEPSEEK_API_KEY
cargo run -p openbot-server
# 打开 http://127.0.0.1:8787
```

常用环境变量：

```text
OPENBOT_BIND=127.0.0.1:8787
OPENBOT_DATA_DIR=./data
OPENBOT_WORKSPACE=.
OPENBOT_AGENT_ID=coder
OPENBOT_MODEL_PROVIDER=deepseek
OPENBOT_MODEL=deepseek-chat
OPENBOT_API_BASE=https://api.deepseek.com
OPENBOT_MODEL_PROTOCOL=chat_completions   # chat_completions | messages | responses
OPENBOT_API_KEY_ENV=DEEPSEEK_API_KEY
OPENBOT_TOOLS=shell,apply_patch
OPENBOT_APPROVAL=on_risk                   # never | on_risk | always
OPENBOT_MAX_STEPS=50
OPENBOT_MAX_TOOL_CALLS=100
OPENBOT_MAX_TOKENS=8192
```

## 验证

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --release -p openbot-core --example bench
```

## HTTP / SSE

```text
POST   /api/sessions                                 创建/复用会话
GET    /api/sessions                                 会话列表
GET    /api/sessions/{id}                            会话摘要
POST   /api/sessions/{id}/messages                   入队用户消息
POST   /api/sessions/{id}/cancel                     取消 active/queued turn
POST   /api/sessions/{id}/approvals/{approval_id}    允许/拒绝工具
GET    /api/sessions/{id}/events?from_seq=N          SSE（durable/ephemeral/lagged）
GET    /healthz /readyz
```

`Accepted`（202）只表示入队；durable 由 `seq` 连续的事件确认。UI 用 `client_msg_id`
对账，未 Committed 显示“发送中”。

## 目录

```text
crates/
  openbot-core      纯数据 + turn 状态机
  openbot-model     协议中立类型
  openbot-model-grok grok sampler 适配
  openbot-store     日志/目录持久化
  openbot-tools     工具契约与内置工具
  openbot-actors    Supervisor/Session/Writer/Worker
  openbot-gateway   HTTP/SSE/UI
  openbot-server    组合根与二进制
  openbot-testkit   测试替身
docs/
  ARCHITECTURE.md   目标架构（不含进度）
  roadmap.md        里程碑、验收、已知限制
```

## 已知限制

M2–M6（Bot、memory、A2A、MCP、skills、code mode、远程 actor）尚未实现；
详细缺口与下一步见 [docs/roadmap.md](docs/roadmap.md)。
