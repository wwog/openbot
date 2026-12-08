# OpenBot

Actor 编排的 Rust Agent SDK：模型协议复用 grok-build，工具对齐 codex，事件日志是唯一真相，附带最小 Web UI。

- 目标架构：[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- 实现进度与已知限制：[docs/roadmap.md](docs/roadmap.md)

## 当前能力（M0–M5；M6 MCP + skills + code mode + UI 最小切片）

- `openbot-core`：Session/Turn/Agent 类型、turn 状态机、durable 事件、审批策略。
- `openbot-model` / `openbot-model-grok`：Chat Completions / Responses / Anthropic Messages 协议层。
- `openbot-store`：每 session append-only JSONL、seq 校验、崩溃后尾部半条恢复、目录记录。
- `openbot-tools`：`shell`、`apply_patch`，含超时、panic 隔离、输出截断与路径边界。
- `openbot-mcp`（M6）：MCP stdio 客户端（initialize / tools.list / tools.call、分页、超时与取消）、
  `mcp__{server}__{tool}` 目录映射与 Tool 适配；能力缺失、未知协议版本、server 错误、子进程退出
  均返回结构化 `McpError` 或 `ToolError::Unavailable`，不静默返回空目录。
- MCP 接线（M6）：`AgentSpec.mcp` 配置进入 `ResolvedAgent.mcp` 快照；server 启动期连接
  `OPENBOT_MCP_SERVERS`，工具注册进统一 `ToolRegistry`；单个 server 失败只降级并写入
  `McpStartupReport`，不阻断启动。
- `openbot-skills`（M6）：`SKILL.md` frontmatter 解析（无 YAML 依赖）、确定性目录索引、
  `render_prompt()` 只输出元数据；`load_skill` 工具按名称读取正文并按需重新校验/截断，
  无效/重复/超限 skill 记录 `SkillIssue` 而不是静默丢弃。
- Skills 接线（M6）：`AgentSpec.skills`（roots/allow/预算）进入 `ResolvedAgent.skills`；
  server 扫描 `OPENBOT_SKILLS_DIR`，`ContextBuilder` 注入元数据索引，`load_skill` 注册进工具目录。
- `openbot-js`（M6）：Boa code mode 沙箱；VM 指令/循环/递归/工具调用/输出/脚本大小全部有硬预算，
  `tools.call` 是唯一宿主入口（同步 JSON 桥），没有文件/网络/进程全局；异步入口在阻塞线程执行，
  bridge panic 隔离为错误。
- Code mode 接线（M6）：`AgentSpec.code_mode`（enabled/nested tools）进入 `ResolvedAgent`；
  server 用 `OPENBOT_CODE_MODE`/`OPENBOT_CODE_MODE_TOOLS` 注册 `exec`，嵌套工具只允许显式 allowlist，
  并复用统一 `ToolRegistry`；exec 风险为 High，一次批准覆盖脚本内调用。
- `openbot-actors`：Supervisor、AgentActor、SessionActor、SessionWriter、TurnWorker；审批、取消、队列、恢复、重试。
- `openbot-actors::bot`：旧 `emit_decision` 路由器保留兼容；新 `profile` 运行时提供
  BotProfile 只读 turn、发现/Session 搜索/记忆/委派/Bot-to-bot/stop。设计见 [docs/BOT.md](docs/BOT.md)。
- `openbot-memory`：带 scope/provenance 的长期事实；recall 关键词 + 时间排序；
  `MemoryScope::Bot` 支持 Profile Bot 自己的记忆，旧 Bot 路由用 conversation scope。
- `openbot-a2a`：Agent Card（可选 Bearer securityScheme）、JSON-RPC `SendMessage/GetTask/CancelTask`、
  TaskStore 的 task↔turn/session/message 映射与 messageId 幂等；`SendStreamingMessage/SubscribeToTask`
  走 SSE，`id=seq`、`Last-Event-ID` 断线回放；HTTP `/.well-known/agent-card.json` + `POST /a2a`；
  `/a2a` 支持 Bearer 鉴权与固定窗口限流（429 + Retry-After）。
  INPUT_REQUIRED 暴露 `metadata.pendingApprovals`；带 `message.taskId` 的 SendMessage
  可通过 `metadata.approvals` resolve 并继续同一 task/turn。
- 恢复与 drain：drain 拒绝新输入、取消队列、到期取消 active、flush 后 ack；kill -9 后尾部半条截断、
  in-flight turn 置 Interrupted；事件 schema v2 写入门禁，v1 日志读取时 upcast 后 replay。
- `openbot-supervisord`：监督 server 子进程、健康检查、异常退出重启、PID 文件、SIGHUP drain+重启、
  SIGTERM drain+退出；与 `/admin/drain`、`/admin/status` 协议配套。
- Node/remote（M5）：`NodeActor` 连接/心跳/租约、command_id 幂等、EventSink 批量回传与终态重试；
  kameo remote wire actor（`openbot.node`）与 `KameoNodePeer`；`RegisterNode` + `EnsureSessionOnNode`
  支持显式指定远端节点创建 session（client_key 幂等，归档发送 StopSession）；远端 session 的
  enqueue/cancel/审批/查询经 `SessionHandle` 代理，durable 事件与摘要状态镜像回本地供 gateway/A2A 读取。
- `openbot-gateway`：HTTP + SSE API 边缘；`id=seq`、`Last-Event-ID` 重连、lagged 断开回放。
  不提供页面，根路径返回 404；默认 UI 由 `packages/app` + `packages/ui` 提供。
- `openbot-server`：组合根与可执行入口。
- `openbot-testkit`：脚本化模型流（含挂起、错误、panic）。

## 快速开始

```bash
cp .env.example .env   # 或直接设置 DEEPSEEK_API_KEY
cargo run -p openbot-server       # 只提供 HTTP/SSE API，根路径不返回页面
pnpm install && pnpm start         # 默认 UI：Electron + React（packages/app）
```

默认 UI 由 `packages/app`（应用层）+ `packages/ui`（组件/Story）构成，经 `apps/desktop`
Electron 外壳加载；服务端 `http://127.0.0.1:8787` 只暴露 API/SSE，不再内嵌 HTML。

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
OPENBOT_TOOLS=exec_command,write_stdin,apply_patch,update_plan,view_image,spawn_agent,send_input,wait_agent,close_agent,request_user_input,request_permissions
OPENBOT_SANDBOX=workspace_write           # read_only | workspace_write | danger_full_access
OPENBOT_NETWORK=0                         # 1 时沙箱内允许网络；默认 restricted
OPENBOT_NETWORK_ALLOW=                    # 非空时只允许这些域名，经本机代理转发
OPENBOT_WRITABLE_ROOTS=                   # 逗号分隔；workspace 之外的额外可写目录
OPENBOT_UNREADABLE_GLOBS=                 # 如 **/.env,**/secrets/**；macOS seatbelt 生效
OPENBOT_MAX_PROCESSES=0                   # RLIMIT_NPROC；0 不限
OPENBOT_MAX_MEMORY_MB=0                   # RLIMIT_AS；0 不限
OPENBOT_CPU_SECONDS=0                     # RLIMIT_CPU；0 不限
OPENBOT_MAX_SPAWN_DEPTH=1                 # 子代理最大嵌套深度；根会话 depth=0
OPENBOT_MCP_SERVERS=                      # JSON 数组，见下
OPENBOT_MCP_TIMEOUT_MS=10000              # 单次 MCP 握手/请求超时
OPENBOT_SKILLS_DIR=                       # 逗号分隔的 skill root；需同时启用 load_skill
OPENBOT_CODE_MODE=0                       # 1 时注册 exec 工具（OPENBOT_TOOLS 需包含 exec）
OPENBOT_CODE_MODE_TOOLS=                  # 脚本可调用的工具，必须是 OPENBOT_TOOLS 的子集
OPENBOT_APPROVAL=on_risk                   # never | on_risk | always
OPENBOT_MAX_STEPS=50
OPENBOT_MAX_TOOL_CALLS=100
OPENBOT_MAX_TOKENS=8192
OPENBOT_DRAIN_TIMEOUT_MS=5000
OPENBOT_ADMIN_TOKEN=                      # 设置后 /admin/* 需要 Bearer
OPENBOT_A2A_TOKEN=                        # 设置后 /a2a 需要 Bearer；Agent Card 声明 scheme
OPENBOT_A2A_RATE_LIMIT=120                # 每窗口请求数；0 关闭
OPENBOT_A2A_RATE_WINDOW_MS=60000
OPENBOT_MOCK_MODE=echo                    # provider=mock 时：echo | hang
OPENBOT_NODE_ID=local
OPENBOT_REMOTE_LISTEN=                    # 例如 /ip4/127.0.0.1/tcp/0
OPENBOT_REMOTE_LEASE_MS=15000
```

内置工具与 codex 对齐（schema/描述/参数逐字保留）：

| 工具 | 作用 |
|---|---|
| `exec_command` | 沙箱内执行命令；`yield_time_ms` 未结束时返回 `session_id` |
| `write_stdin` | 向运行中的会话写 stdin 并轮询增量输出 |
| `apply_patch` | FREEFORM codex patch；不支持 freeform 的 provider 降级为 `{"input": "..."}` |
| `update_plan` | 计划步骤与唯一 `in_progress` 校验 |
| `view_image` | 读取 workspace 内图片并以 base64 交给模型 |
| `spawn_agent` / `send_input` / `wait_agent` / `close_agent` | 真实子 session；嵌套深度由 `OPENBOT_MAX_SPAWN_DEPTH` 限制 |
| `request_user_input` | 通过审批卡提问，回答写入审批 reason 并按 question id 返回 |
| `request_permissions` | 显式申请额外 network/file_system 权限；始终走审批 |

`shell` 仅保留给旧配置，不在默认工具集中。沙箱按平台引入独立 crate：

- macOS：`openbot-sandbox-mac`，Seatbelt（策略与 codex `.sbpl` 同源）；
- Linux：`openbot-sandbox-linux`，bubblewrap + Landlock/seccomp helper（bwrap 缺失时用 helper）；
- Windows：`openbot-sandbox-win`，MXC 优先；未启用 `mxc` feature 或 probe 失败时退到
  AppContainer 后备。

`workspace_write` 只允许写 cwd、`OPENBOT_WRITABLE_ROOTS` 和临时目录，网络默认关闭。
`danger_full_access` 必须在配置中显式选择，`exec_command` 的
`sandbox_permissions=require_escalated` 也会先经过审批。命令安全移植 codex 白名单：
只读命令可自动批准；`rm -f`、`find -delete`、`git` 等永不自动批准；用户批准过的
非危险命令前缀在 session 内复用。

网络授权：`OPENBOT_NETWORK=1` 且 `OPENBOT_NETWORK_ALLOW` 非空时，子进程环境被注入
`HTTP(S)_PROXY`，seatbelt 只放行到本机代理端口；代理按 allowlist 放行 CONNECT/HTTP，
DNS 和直连被拒绝。allowlist 为空表示全网络。Linux 的 allowlist 代理尚未实现，会 fail closed。

会话目录使用 SQLite（`data/openbot.db`），事件仍是每 session JSONL。SQLite 只存
id/name/project/status/spec，启动不再扫目录；旧版 `record.json` 会自动导入。项目 API：

```text
POST   /api/projects                    创建项目（name + 可选 root_path）
GET    /api/projects                    项目列表
GET    /api/projects/{id}               项目详情
DELETE /api/projects/{id}               删除项目（session 变为自由会话）
POST   /api/sessions                    name/project_id 可选；cwd 缺省用项目根目录
GET    /api/sessions?project_id=...     按项目过滤
```

MCP server 配置示例（`OPENBOT_MCP_SERVERS` 是 JSON 数组，工具名进入 `OPENBOT_TOOLS`）：

```bash
export OPENBOT_MCP_SERVERS='[{"name":"filesystem","command":"npx","args":["-y","@modelcontextprotocol/server-filesystem","/tmp"],"env_from_parent":["MCP_TOKEN"]}]'
export OPENBOT_TOOLS=exec_command,write_stdin,apply_patch,mcp__filesystem__read_file
```

`env_from_parent` 只保存变量名，值从 server 进程环境读取；MCP 子进程默认只继承
PATH/HOME 等白名单，provider 密钥不会自动透传。

Skills 目录格式（每个子目录一个 `SKILL.md`；索引只含 name/description，正文通过
`load_skill` 按需加载）：

```text
skills/
  release-notes/
    SKILL.md     # frontmatter: name, description; 正文是加载后才进入上下文的指令
```

server 启动期接线：

```bash
export OPENBOT_SKILLS_DIR=skills
export OPENBOT_TOOLS=exec_command,write_stdin,apply_patch,load_skill
```

`OPENBOT_SKILLS_DIR` 扫描结果进入 `AgentSpec.skills` → `ResolvedAgent.skills`；
`ContextBuilder` 每轮只注入 name/description 索引，正文由 `load_skill` 按需读取。
索引非空但 `OPENBOT_TOOLS` 未启用 `load_skill` 时启动 fail fast，避免 prompt 指向不可用工具。

嵌入 SDK 时可直接复用同一套 API：

```rust
let index = std::sync::Arc::new(openbot_skills::SkillIndex::load("skills"));
prompt.push(index.render_prompt());
tools.register(openbot_skills::load_skill_tool(index))?;
```

## 验证

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm check:architecture && pnpm test:frontend && pnpm build
cargo run --release -p openbot-core --example bench
```

## HTTP / SSE

根路径 `/` 不提供 HTML（默认 UI 见 `packages/app`）；以下为服务端全部对外入口。

```text
POST   /api/sessions                                 创建/复用会话
GET    /api/sessions                                 会话列表
GET    /api/sessions/{id}                            会话摘要
PATCH  /api/sessions/{id}                            重命名（空串清除）
POST   /api/sessions/{id}/messages                   入队用户消息
POST   /api/sessions/{id}/cancel                     取消 active/queued turn
POST   /api/sessions/{id}/approvals/{approval_id}    允许/拒绝工具
GET    /api/sessions/{id}/events?from_seq=N          SSE（durable/ephemeral/lagged）
POST   /api/bots/{conversation}/messages             [deprecated] 旧 Bot 路由
GET    /api/bots/{conversation}/messages?limit=N     [deprecated] 旧 Bot 消息
GET    /api/bots/{conversation}/events               [deprecated] 旧 BotEvent SSE
GET    /api/bots                                     Bot Profile 列表
POST   /api/bots                                    创建 Bot Profile
GET    /api/bots/{bot_id}                           读取 Bot Profile
DELETE /api/bots/{bot_id}                           删除 Bot
GET    /api/bots/{bot_id}/card                      发现卡
GET    /api/bots/{bot_id}/memory?query=&limit=N     读取 Bot 记忆
GET    /api/bots/{bot_id}/threads/{thread_id}/messages  线程消息
POST   /api/bots/{bot_id}/threads/{thread_id}/messages  发消息（202 Accepted）
GET    /api/bots/{bot_id}/threads/{thread_id}/events    Profile Bot SSE
POST   /api/bots/{bot_id}/threads/{thread_id}/stop      停当前 turn
# 旧 conversation 路由保留为 deprecated 兼容路径；M10.5 UI 迁移后移除。
GET    /.well-known/agent-card.json                  A2A Agent Card
POST   /a2a                                          JSON-RPC（流式方法返回 SSE，支持 Last-Event-ID）
GET    /healthz /readyz
POST   /admin/drain                                  drain（Bearer token 可选）
GET    /admin/status                                 drain/版本状态
```

A2A INPUT_REQUIRED 续接示例（同一 taskId，不新建 turn）：

```json
{
  "jsonrpc": "2.0",
  "id": "continue",
  "method": "SendMessage",
  "params": {
    "message": {
      "role": "user",
      "parts": [{ "kind": "text", "text": "approve" }],
      "messageId": "msg_approve_1",
      "taskId": "turn_...",
      "contextId": "sess_...",
      "metadata": {
        "approvals": [{ "approvalId": "appr_...", "decision": "approve" }]
      }
    }
  }
}
```

外部监督：

```bash
# 先构建 server，默认查找同目录 openbot-server
cargo build -p openbot-server --bins
OPENBOT_SUPERVISORD_BIN=target/debug/openbot-server \
  target/debug/openbot-supervisord
# SIGHUP = drain + 重启；SIGTERM/SIGINT = drain + 退出
```

`Accepted`（202）只表示入队；durable 由 `seq` 连续的事件确认。UI 用 `client_msg_id`
对账，未 Committed 显示“发送中”。

## 目录

```text
crates/
  openbot-core      纯数据 + turn 状态机
  openbot-model     协议中立类型
  openbot-model-grok grok sampler 适配
  openbot-store     JSONL 事件日志 + SQLite 目录/项目
  openbot-sandbox-mac   macOS Seatbelt 沙箱
  openbot-sandbox-linux Linux bwrap + Landlock/seccomp helper
  openbot-sandbox-win   Windows MXC + AppContainer 后备
  openbot-tools     工具契约、内置工具、命令安全评估
  openbot-memory    长期记忆 + provenance
  openbot-a2a       Agent Card + JSON-RPC + TaskStore
  openbot-mcp        MCP stdio client + tool catalog
  openbot-skills     SKILL.md index + progressive loading
  openbot-js         Boa code mode sandbox
  openbot-actors    Supervisor/Session/Writer/Worker + Bot
  openbot-gateway   HTTP/SSE/UI
  openbot-server    组合根与二进制
  openbot-testkit   测试替身
docs/
  ARCHITECTURE.md   目标架构（不含进度）
  roadmap.md        里程碑、验收、已知限制
```

## 已知限制

M4 的 snapshot/压缩与未来 schema 字段迁移尚未实现；M5 的远端事件镜像只含 durable 事件（无 token delta）、
镜像/placement 不跨本地重启持久化、peer allowlist 与持久 EventSink 仍是边界；M6 已完成 MCP/skills/code mode 接线与 UI 最小切片（Bot 专用聊天、MCP/skills 管理页、
artifact/reasoning 展开、多会话并发视图等 UI 扩展待做；skills 热更新、per-session MCP 隔离、
code mode 逐工具审批未做）；A2A push notifications 未做。
memory 目前是关键词召回而非向量检索；Bot SSE 是 live-only。详细缺口见 [docs/roadmap.md](docs/roadmap.md)。
