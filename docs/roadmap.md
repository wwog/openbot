# OpenBot 实现路线

> 目标架构见 [ARCHITECTURE.md](./ARCHITECTURE.md)。本文只放阶段、验收、证据和开放问题，不定义最终架构。

## 0. 当前状态（2026-12-07）

M0 + M1 + M2 + M3 + M4 + M5 + M6 + M7 + M8 已落地：

- `openbot-core`：类型化 id、AgentSpec/SessionSpec、durable 事件、Turn 状态机、TurnOutcome、审批策略。
- `openbot-model` + `openbot-model-grok`：协议层（此前已完成）。
- `openbot-store`：每 session append-only JSONL、seq 连续性校验、尾部半条截断恢复、目录记录。
- `openbot-tools`：Tool 契约、registry、超时/取消/panic 隔离/输出截断；codex 工具集
  `exec_command`/`write_stdin`/`apply_patch`/`update_plan`/`view_image`/子代理/权限；seatbelt/bwrap 沙箱。
- `openbot-actors`：Supervisor、AgentActor、SessionActor、SessionWriter、TurnWorker、审批 resolver、恢复。
- `openbot-gateway`：HTTP + SSE + 内嵌最小 UI；`id=seq`、`Last-Event-ID`、lagged 断开回放。
- `openbot-server`：组合根、env 配置、bin。
- `openbot-testkit`：脚本化模型（文本、工具、挂起、流错误、preflight 错误、panic）。
- Bot（M2）：`BotSpec/BotDecision`、`ConversationStore/BindingStore`（内存+文件）、
  `BotActor` Ingest 队列、`emit_decision` 结构化路由、2 轮硬上限、fallback、dispatch/ensure_session、
  显式 session 快路径、Supervisor `RegisterBot/EnsureBot` 接线、HTTP/SSE 入口。
- Memory（M2）：`MemoryStore` scope/provenance/recall/write，内存+文件实现；Bot 自动召回，
  `emit_decision.remember` 写入 provenance。
- A2A（M3）：Agent Card、JSON-RPC `SendMessage/GetTask/CancelTask`、TaskStore
  task↔turn/session/messageId 映射与幂等、INPUT_REQUIRED/COMPLETED/CANCELED/FAILED 状态映射、
  HTTP `/.well-known/agent-card.json` + `POST /a2a`、文件 TaskStore；`SendStreamingMessage/SubscribeToTask`
  的 SSE 帧、`id=seq`、`Last-Event-ID` 回放。
- 恢复/drain（M4）：Supervisor drain ack、Session 拒绝新输入/取消队列/到期取消 active/writer flush；
  kill -9 后尾部半条截断、in-flight turn 置 Interrupted、文件日志重启恢复；事件 schema v2 写入门禁、
  v1 日志 upcast 后 replay；`openbot-supervisord` 子进程监督、健康检查、PID、异常重启、
  SIGHUP drain+restart、SIGTERM drain+退出；`/admin/drain`、`/admin/status` Bearer 保护。
- Node/remote（M5）：NodeActor 状态机（Connecting/Ready/Unreachable/Draining/Stopped）、
  心跳租约、command_id 幂等缓存、EventSink 批量回传按 seq 去重、终态批次失败重试直到 ack；
  kameo remote wire actor（`openbot.node`）、`KameoNodePeer`、`SupervisorNodeService`；
  server `OPENBOT_REMOTE_LISTEN` 可选注册。

门禁状态：

- `cargo fmt --all --check`：通过。
- `cargo clippy --workspace --all-targets -- -D warnings`：通过。
- `cargo test --workspace`：529 passed（含 server/进程端到端、a2a、gateway、actors 子代理/用户输入、
  seatbelt 写入边界、apply_patch 顺序/覆盖、工具 golden schema）。
- 微基准（本机 release）：turn 全迁移 73.1 ns/op；事件 serde 往返 731.9 ns/op。
- 本机 HTTP 粗测：创建 session p99 1.23ms（60 次）；in-process `Accepted` p99 1.16ms（测试 `enqueue_accepted_p99_stays_within_memory_slo`）。
- 未实现 `Strict` 模式（commit 后才 Accepted）；当前是 Balanced：Accepted 先于 durable commit。

真实 provider smoke（DeepSeek Chat）：

- 文本流式：`TurnCompleted`、usage、TTFT 指标正常。
- 工具往返：`shell` 调用 → `ToolResult` → 第二轮模型 → 完成。
- 审批：`OPENBOT_APPROVAL=always` 下 UI 展示风险/参数/超时，允许后工具执行并完成。
- UI：会话历史、流式文本、工具卡、审批卡、取消按钮均可用。
- Bot HTTP/SSE：真实 DeepSeek 调用 `emit_decision`；`remember` 写入 memory provenance；
  同一 conversation 的第二条消息召回该事实并按“偏好中文”回答。
- A2A：真实 DeepSeek 下 Agent Card 可发现；`SendMessage` 返回 submitted task；
  `GetTask` 轮询到 completed 并返回 final artifact。
- A2A streaming：真实 DeepSeek 下 `SendStreamingMessage` 返回 submitted/working 状态帧与
  completed Task artifact；带 `Last-Event-ID` 的 `SubscribeToTask` 只回放后续终态。

## 1. M0/M1 验收清单

| 验收 | 测试/文件 | 结果 |
|---|---|---|
| 非法 turn 迁移、双终态 | `openbot-core/src/turn_test.rs` | 通过 |
| seq 单调、回放、尾部半条 | `openbot-store/src/{log,file_log}_test.rs` | 通过 |
| 单 session 文本端到端 | `openbot-server/tests/e2e.rs::http_session_message_and_sse_reconnect` | 通过 |
| 工具调用回填 | `openbot-actors/src/session/actor_test.rs::tool_turn_executes_and_feeds_result_back` | 通过 |
| 审批允许/拒绝/超时 | `actor_test.rs` 三个 approval 用例；`gateway/routes_test.rs` | 通过 |
| 取消（采样中/等审批/排队中） | `actor_test.rs` cancel 用例 | 通过 |
| SSE `Last-Event-ID` 重连 | `e2e.rs`、`gateway/sse_test.rs` | 通过 |
| 崩溃恢复 / 重启历史 | `supervisor_test.rs::startup_restores...`、`e2e.rs::file_store_restart...` | 通过 |
| worker panic 隔离 | `actor_test.rs::worker_panic_is_contained...` | 通过 |
| golden：事件 JSON / 工具 schema / AgentSpec hash / emit_decision schema | `event_test.rs`、`shell_test.rs`、`apply_patch_test.rs`、`spec_test.rs`、`bot/context_test.rs` | 通过 |
| Bot 结构化路由 / 2 轮上限 | `bot/context_test.rs`、`bot/actor_test.rs::round_limit_is_two_and_falls_back_to_ask` | 通过 |
| Bot dispatch / ensure_session / 快路径 | `bot/actor_test.rs`、`supervisor_test.rs::bot_ensure_session_dispatches_through_supervisor` | 通过 |
| Bot 重启不丢绑定与上下文 | `bot/actor_test.rs::restart_reuses_persisted_binding_and_recent_context` | 通过 |
| conversation 绑定 TTL | `bot/actor_test.rs::expired_binding_is_removed_before_routing` | 通过 |
| Memory recall/write + provenance | `openbot-memory/src/store_test.rs`、`bot/actor_test.rs::remember_writes_memory_with_provenance_and_recalls_it` | 通过 |
| Bot HTTP/SSE 入口 | `gateway/routes_test.rs::bot_http_ingests_and_streams_bot_events`、`server/tests/e2e.rs::bot_http_entry_routes_through_server_composition` | 通过 |
| A2A Agent Card golden | `openbot-a2a/src/card_test.rs` | 通过 |
| A2A Send/Get + messageId 幂等 | `openbot-a2a/src/service_test.rs::send_get_task_and_message_id_idempotency` | 通过 |
| A2A Cancel / INPUT_REQUIRED | `service_test.rs::cancel_task_maps_to_canceled`、`approval_maps_to_input_required_and_resumes` | 通过 |
| A2A 审批续接 / taskId 续接 | `service_test.rs::approval_input_required_continues_same_task_via_task_id`、`routes_test.rs::approval_continuation_over_http_reuses_same_task` | 通过 |
| A2A TaskStore 文件重启幂等 | `openbot-a2a/src/store_test.rs` | 通过 |
| A2A HTTP Card/JSON-RPC | `openbot-a2a/src/routes_test.rs`、`server/tests/e2e.rs::a2a_http_card_send_get_and_idempotency` | 通过 |
| A2A Bearer 鉴权 / 限流 | `routes_test.rs::bearer_auth...`、`rate_limit_returns_429...`、`server/tests/a2a_auth_e2e.rs` | 通过 |
| A2A SSE 流式/Last-Event-ID | `service_test.rs::streaming_frames...`、`routes_test.rs::streaming_sse...`、`server/tests/e2e.rs::a2a_streaming...` | 通过 |
| Drain（active/queued/拒绝新输入） | `supervisor_test.rs::drain_cancels_active_turn...` | 通过 |
| kill -9 恢复（半条/in-flight） | `supervisor_recovery_test.rs::kill9_partial_tail...` | 通过 |
| Schema 门禁 / v1 replay | `event_test.rs` v1 upcast、`supervisor_recovery_test.rs` v1 日志 replay | 通过 |
| Admin drain/token/readyz | `gateway/routes_test.rs::admin_drain_requires_token_and_flips_readyz` | 通过 |
| 进程级 kill -9 + SIGHUP 更新 | `server/tests/supervisord_e2e.rs::supervisord_recovers_child_after_kill9_and_drains_on_update` | 通过 |
| Node 心跳/租约/Unreachable | `actors/node/actor_test.rs::heartbeat_sets_ready_and_lease_expiry...` | 通过 |
| 远端命令幂等 | `node/actor_test.rs::command_retry_is_idempotent_after_lost_ack`、`node/service_test.rs` | 通过 |
| 远端订阅终态不丢 | `node/actor_test.rs::subscription_delivers_terminal_batch_with_retry`、`partition_marks...` | 通过 |
| EventSink 批量去重 | `node/sink_test.rs` | 通过 |
| kameo remote 接线 | `node/remote_test.rs::kameo_remote_self_lookup_roundtrip` | 通过 |
| 显式 node placement | `supervisor_test.rs::placement_spawns_on_explicit_node...`、`placement_rejects_unknown_node...` | 通过 |
| 远端命令代理 | `supervisor_remote_test.rs::remote_session_commands_and_events_are_proxied...`、`remote_cancel_is_forwarded...` | 通过 |
| 远端经 gateway 交互 | `gateway/routes_test.rs::session_placed_on_remote_node_is_usable_through_local_gateway` | 通过 |
| 首 token 前重试 / 后不重试 | `actor_test.rs` retry 用例 | 通过 |
| UI 冒烟 | 浏览器实测：创建会话、流式回复、工具卡、审批允许 | 通过 |
| Accepted p99 | `actor_test.rs::enqueue_accepted_p99_stays_within_memory_slo` | 1.16ms ≤ 20ms |

## 2. 已知限制（M1）

1. **恢复依赖 Agent 已注册**：`SessionRecord` 只存 `AgentRef`，重启恢复要求该 `(id, version)` 仍能在本次启动的 registry 中解析；否则跳过该 session（日志保留），没有 `Degraded` 占位 actor。
2. **没有 snapshot/transcript 投影**：启动恢复是完整 replay；没有 snapshot、投影 lag、SQLite 读模型。
3. **队列不跨重启**：非终态 turn（Queued/TurnStarted）统一补 `TurnInterrupted`，不自动重发。
4. **Steer 未实现**：`EnqueueMode` 只有 Queue/Interrupt。
5. **性能门禁未进 CI**：只有微基准示例与本机粗测；没有 p99 回归门禁、没有 1k session 负载。
6. **`openbot-api` 未独立**：M1 的 service DTO 放在 `openbot-core`/`openbot-actors` 公开模块；协议边缘（gateway）仍只依赖 actor 命令类型。
7. **UI 最小集**：无审批历史页、无 reasoning 全文查看、无 artifact 展开、无多会话并发视图。
8. **审批超时 5 分钟**由 env 配置；超时后写 `ApprovalResolved(Deny)`，迟到 resolve 返回 `resolved=false`。
9. **content hash** 使用 SHA-256 覆盖 spec 语义字段；工具 schema、prompt 变更需要重新注册版本。
10. **`shell` 风险分级只是提示**：真正隔离仍依赖后续 sandbox/runtime；M1 只有 cwd 相对路径边界与 env scrub。
11. **`client_msg_id` 幂等只覆盖进程生命周期**：重启后未完成 turn 已标记 Interrupted，重试会作为新输入；持久幂等属于 M3 TaskStore。
12. **取消后的副作用不做回滚**：工具已产生的写入保留；`ToolResult` 若在终态后到达会被 epoch 围栏丢弃。

## 2.1 M2 完成清单

- Ingest 立即返回 `BotAccepted`；每 conversation 一个 BotActor，mailbox 串行、路由 task 不占 actor。
- 路由模型只允许 `emit_decision`；第 1 轮 Auto、第 2 轮强制 Function；两轮无决定走 Ask fallback。
- `reply/ask/ignore/dispatch/ensure_session` 五种决定；dispatch 前校验目录，ensure_session 用 conversation 稳定 client_key。
- conversation→session 绑定持久化（TTL），最近 20 条消息持久化；新 BotActor 用同一 store 能恢复绑定和上下文。
- 显式 `target_session` 快路径跳过模型。
- Supervisor 注册 BotSpec、按 conversation 懒创建 BotActor，`SupervisorBotServices` 完成目录/创建/派发。
- MemoryStore scope/provenance/recall/write；Bot 自动召回，`remember` 写入来源（bot/message/model）。
- HTTP/SSE：`POST /api/bots/{conversation}/messages`、`GET .../messages`、`GET .../events`。

M2 已知边界（不阻塞 M3）：

- memory recall 是关键词 + CJK bigram，不是向量检索；无 embedding 后端。
- Bot SSE 是 live-only；历史消息用 `GET /messages`，重连不回放 BotEvent。
- Bot 暂无专用聊天 UI；HTTP/SSE API 已可消费。
- Bot 审计目前落在 BotEvent/消息/provenance，不单独建审计日志。

## 2.2 M3 清单与边界

已完成：

- taskId=TurnId、contextId=SessionId、messageId→task 的 TaskStore 索引，内存+文件实现。
- `SendMessage` 幂等：重复 messageId 返回同一 task，不重复 enqueue。
- `GetTask` 从 SessionLog 投影状态；`CancelTask` 取消对应 turn 后返回终态。
- 状态映射：Submitted/Working/InputRequired/Completed/Canceled/Failed；Completed 返回 final artifact。
- Agent Card：JSONRPC、streaming=true、skills、supportedInterfaces；可选 Bearer securityScheme。
- HTTP：`GET /.well-known/agent-card.json`（公开）、`POST /a2a`（Bearer + 固定窗口限流）。
- A2A 边缘：缺/错 token 返回 401 + `WWW-Authenticate`；超限返回 429 + `Retry-After`；
  限流按 Bearer token（无鉴权时 anonymous）分桶，Card 不占桶。
- `SendStreamingMessage` / `SubscribeToTask`：durable Event → status-update/Task 帧，SSE `id=seq`，
  `Last-Event-ID` 从 SessionLog 回放后续事件；lagged 时断开由客户端重连。
- token delta 不进入 A2A 流；artifact 只在终态 Task 中返回。
- INPUT_REQUIRED 的 Task 与流式 status.message 都暴露 `metadata.pendingApprovals`；续接
  `SendMessage.message.taskId` 携带 `metadata.approvals` resolve 同一 task/turn，不新建 turn；
  续接 messageId 幂等。

M3 已知边界（不阻塞 M4）：

- push notifications 未做；鉴权只有单 Bearer token，未做多租户/scope。
- `TaskStore` 是每 task JSON + message 索引文件；未接 SQLite。
- 流式帧只投影状态边界，不转发 assistant delta。

## 2.3 M4 清单与边界

已完成：

- `Drain { deadline_ms } → DrainAck`：拒绝新 session/turn，取消排队 turn，active 到期取消，writer flush 后 ack；
  `IsDraining` 驱动 `/readyz` 503；server Ctrl-C 先 drain 再退出。
- kill -9 恢复：文件日志尾部半条截断；启动 replay 把未完成 turn 写 `TurnInterrupted`；
  `SessionRecovered` 先于新 turn；恢复后可继续 enqueue。
- 事件 schema：写入必须 v2；replay 接受 v1..=v2，v1 显式 upcast 到 v2；低于/高于范围拒绝。
- `openbot-supervisord`：拉起/健康检查/PID/异常重启；SIGHUP drain+restart；SIGTERM/SIGINT drain+退出；
  drain 通过 `/admin/drain`，随后 SIGTERM 让 axum 退出；`/admin/status` 可查询。
- 进程级测试：真实 child `kill -9` 后 supervisor 重启、replay 出 `TurnInterrupted`；SIGHUP 让 active turn
  以 `TurnCancelled` 结束并重启；SIGTERM 后进程与健康检查一起消失。

M4 已知边界（不阻塞 M5）：

- snapshot/压缩/投影重建未做；恢复仍是 replay 全量日志。
- schema 只支持 v1→v2 identity；未来字段迁移需真实 upcaster。
- drain 期间 HTTP 连接靠 axum graceful shutdown；未做 Last-Event-ID 断线提示。
- supervisord 的二进制替换由外部完成（SIGHUP 重新 exec 同路径）。
- `openbot-supervisord` bin 暂随 `openbot-server` package，复用组合根构建与进程测试；后续可拆独立 crate。

## 2.4 M5 清单与边界

已完成：

- `NodePeer`/`EventSource`/`EventSink` 端口；NodeActor 连接状态、心跳 lease、Unreachable 语义。
- command_id 本地缓存 + 远端 service 缓存；丢失 ack 后重试不会重复执行。
- 订阅先从 SessionLog 按 seq 回放，再切 EventBus；批次按 seq 去重，终态批次失败持续重试直到 ack。
- kameo remote：`RemoteNodeActor`（remote id `openbot.node`）、execute/deliver/heartbeat 三种 remote message、
  `KameoNodePeer` lookup/ask、`SupervisorNodeService` Spawn/Stop/EventSink。
- server 可选 `OPENBOT_REMOTE_LISTEN` 启动 swarm 并注册 `node/{id}`；自环 lookup 测试通过。
- 显式 placement：`RegisterNode` 注册远端 `NodePeer`，`EnsureSessionOnNode` 通过
  `SpawnSession` 在指定节点创建/复用 session；client_key 幂等，`SessionInfo.node` 标记节点；
  远端 session 归档会发送 `StopSession`。
- 远端命令/事件代理：`SessionHandle` 统一本地/远端命令，gateway/A2A 通过 `RemoteSessionClient`
  代理 enqueue/cancel/resolve_approval/query；远端 durable 事件轮询镜像回本地 SessionLog/EventBus，
  摘要状态随 TurnStarted/终态事件同步，本地 SSE/A2A/会话列表无需区分 placement。归档时取消镜像。

M5 已知边界（不阻塞 M6）：

- 事件镜像只搬运 durable 事件，不转发 token delta；流式文本在 turn 结束后一次性可见。
- mirror/placement 状态不持久化，本地 Supervisor 重启后不自动恢复远端镜像。
- 无自动 placement、迁移或 failover；节点注册仍由服务端代码显式完成。
- 心跳目前由调用方/测试驱动，没有独立后台 heartbeat loop。
- EventSink 默认内存实现；未持久化 pending 批次。
- remote 传输未做 peer allowlist/身份校验/TLS；部署层负责。
- `Subscribe` 在本地 NodeActor 启动 source→peer 转发；不是远端反向命令。

## 2.5 M6 清单与边界

已完成（MCP 客户端 + server 接线）：

- `openbot-mcp`：MCP stdio 客户端，`initialize`/`notifications/initialized`、`tools/list`（cursor 分页、
  游标循环检测、页数/工具数上限）、`tools/call`；请求 id 乱序关联，写读均有超时。
- 工具目录：`mcp__{server}__{tool}` 名称映射（非法字符替换、超长稳定哈希截断）、inputSchema 校验与缺省、
  annotations → 风险（destructive > readOnly）、重复模型名跳过并记录 `McpCatalogIssue`。
- Tool 适配：raw 名称回传、text/image 内容块映射、audio/resource 等显式文本标记、结构化输出回退、
  输出预算截断；注册进 `ToolRegistry` 后走统一的超时/取消/审批路径。
- 进程安全：stdio 子进程环境先 clear，再继承 PATH/HOME 等白名单，最后叠加显式 `with_env`；
  provider 密钥不会默认透传给 MCP server。
- 显式降级：tools capability 缺失、未知协议版本、server JSON-RPC error、server→client 请求
  （回 `METHOD_NOT_FOUND` 并发布通知）、transport EOF、超时/取消都返回结构化 `McpError`；
  子进程崩溃经适配器变为 `ToolError::Unavailable`，不挂起 turn。
- 契约测试：initialize/tools wire golden、分页与游标循环、乱序并发响应、超时清理 + `notifications/cancelled`、
  capability/版本门禁、真实 stdio 子进程 round-trip 与崩溃恢复。
- Agent 配置：`AgentSpec.mcp: Vec<McpServerRef>` 参与 content_hash；校验 server 名/命令/env 冲突；
  `ResolvedAgent.mcp` 固定配置快照，`AgentHealth` 暴露 `mcp_server_count`。
- Server 接线：`OPENBOT_MCP_SERVERS` JSON → AgentSpec；启动期并行连接并按配置顺序注册工具；
  `env_from_parent` 只解析变量名；单 server 失败/工具名冲突只降级进 `McpStartupReport`，不阻断启动；
  `ServerApp` 暴露报告，allowlist 在降级时允许缺失的 `mcp__` 工具、内置工具拼写仍 fail fast。
- 接线契约测试：JSON 配置解析、spec 校验/hash golden、connector 注册/冲突/降级、真实 spawn 失败经
  `compose` 进入报告。
- `openbot-skills`：`SKILL.md` frontmatter 解析（引号/块标量/CRLF/BOM，无 YAML 依赖）、
  确定性目录扫描、重复/无效/超大 skill 的 `SkillIssue`、1MB 文件与 256 skill 上限。
- 渐进加载：`SkillIndex::render_prompt()` 只输出 name/description 并受字符预算约束；
  `load_skill` 工具按名称读取正文，重新校验 frontmatter 名称、截断输出；prompt 与工具共享同一索引。
- skills 契约测试：metadata 解析、索引排序/去重/issue、prompt 不含正文、正文按需读取并感知磁盘更新、
  ToolRegistry 端到端加载。
- skills 接线：`AgentSpec.skills`（roots/allow/max_index_chars）参与 content_hash；
  `ResolvedAgent.skills` 在 resolve 时扫描并按 allow 过滤；`AgentHealth` 暴露 skill/issue 计数。
- server 接线：`OPENBOT_SKILLS_DIR` → SkillPolicy；`ContextBuilder` 每轮注入元数据索引；
  `build_tools` 注册 `load_skill`，索引非空但未启用该工具时 fail fast；`ServerApp.skills` 暴露 issues。
- skills 接线契约测试：spec 校验/hash、resolved allowlist、context prompt 隔离正文、
  server compose 扫描、缺 `load_skill` 权限拒绝启动。
- `openbot-js`：Boa code mode 沙箱；VM 指令（fuzz 指令计数）、循环、递归、栈、工具调用、输出、
  工具结果、脚本大小预算；`tools.call` 是唯一宿主入口，无文件/网络/进程全局。
- 执行模型：同步 `run` 供专用线程，`execute` 走 tokio blocking pool；bridge panic 隔离为错误；
  工具调用预算即使被脚本 catch 也会在结束后判失败。
- code mode 契约测试：表达式/输出捕获、JSON 工具桥、工具错误、预算终止（指令/循环/递归/工具/输出/
  脚本大小）、sandbox 无 ambient host、bridge panic 隔离、async 阻塞执行。
- code mode 接线：`AgentSpec.code_mode`（enabled/tools）参与 content_hash；`ResolvedAgent.code_mode`
  快照；`AgentHealth` 暴露开关。
- server 接线：`OPENBOT_CODE_MODE`/`OPENBOT_CODE_MODE_TOOLS` → exec 注册；嵌套 registry 只含显式
  allowlist 且必须是 Agent 工具策略子集，并排除 exec 自身；exec 风险 High（一次批准覆盖脚本内调用）；
  缺 exec/tool 时启动 fail fast。
- code mode 接线契约测试：provider 注册/嵌套执行/未知工具/权限 fail fast、真实 `compose` 后经
  `ServerApp.tools` 执行 exec 调用 shell。
- UI 最小切片：会话列表/新建/切换；SSE 流式文本、工具卡、审批卡（允许/拒绝/迟到决定）、取消；
  会话详情对话框展示 session/agent/status/workspace/created/last seq/active turn；断线 lagged 重连。
- UI 契约测试：HTTP 页面选择器 + sessions/detail API 字段；真实 Chrome e2e 覆盖创建会话、
  流式回复、审批点击与会话详情。

M6 已知边界（不阻塞下一阶段）：

- code mode 嵌套工具调用复用 exec 批准，无逐工具审批/风险提示；无 wall-clock 抢占，
  依赖指令预算终止，预算值暂未 env 化，subprocess/可替换 runtime 未做。
- skills 索引在 resolve/启动时固定；无文件监听/热更新，server env 暂未暴露 allowlist 与 index 预算配置。
- MCP 连接是进程级、按默认 Agent 配置共享；per-session 隔离、`McpScope::Agent` 显式共享、
  多 Agent 独立 MCP 目录尚未做。
- `notifications/tools/list_changed` 只转发，不自动刷新目录；resources/prompts、HTTP/OAuth transport、
  server→client sampling/roots 未实现。
- UI 扩展仍待做：Bot 专用聊天、MCP/skills 管理页、artifact/reasoning 全文、多会话并发视图；
  `packages/app` React 宿主仍是占位。

## 2.6 M7 清单与边界（codex 工具层对齐）

已完成：

- 工具命名/参数/描述对齐 codex：`exec_command`、`write_stdin`、`apply_patch`（Freeform +
  Lark grammar）、`update_plan`、`view_image`、`request_user_input`、`request_permissions`。
- `apply_patch` 语义对齐 codex：hunk 顺序应用、Add 覆盖、Move 覆盖目标、输出
  `Success. Updated the following files:` + `A/M/D`；接受原始 freeform、`input`、旧 `patch` 字段。
- `exec_command`：codex 参数（`cmd/workdir/tty/yield_time_ms/max_output_tokens/shell/login/
  sandbox_permissions/justification/prefix_rule`）；未结束时返回 `session_id`，`write_stdin`
  增量续接；输出 JSON 含 `wall_time_seconds/output/exit_code/session_id`。
- 沙箱：`SecurityProfile` 增加 `writable_roots/readable_roots/unreadable_globs` 与
  `max_processes/max_memory_mb/cpu_seconds`；macOS seatbelt、Linux bwrap；
  `read_only` 禁止 apply_patch，`workspace_write` 只写 cwd/roots/临时目录。
- 网络：默认断网；`network=true` + allowlist 时启动本机代理，seatbelt 只放行代理端口，
  代理按域名放行 CONNECT/HTTP，DNS/直连被拒绝；allowlist 为空表示全网络。
- 资源与进程：`RLIMIT_CPU/AS/NPROC`；`setsid` + 进程组 kill；PTY 用 `posix_openpt` +
  `TIOCSCTTY`，`tty=true` 是完整 PTY。
- apply_patch IO 改为 `openat + O_NOFOLLOW` 逐级打开，消除 check-then-write symlink 竞态。
- 提权：`require_escalated` 与 `request_permissions` 强制审批，`ApprovalPolicy::Never`
  下直接拒绝；批准后本次命令脱离沙箱或合并额外权限。
- 子代理：`spawn_agent/send_input/wait_agent/close_agent` 创建真实 child session；
  `SessionSpec.metadata` 携带 parent/depth，`AgentLimits.max_spawn_depth` 默认 1；
  `wait_agent` 从 child SessionLog 读取终态和 final message。
- `request_user_input` 复用审批通道：一次审批承载 1–3 个问题，`reason` 承载回答；
  审批卡新增回答输入框。
- 系统提示词：`openbot-server/src/prompts/codex_default.md` 逐字复用 codex default；
  sandbox/approval 文本按 codex permissions 模板组合。
- 测试：exec_command 输出/退出码/中断续接/取消、seatbelt 写入边界、apply_patch 覆盖/顺序、
  工具 golden schema、子代理真实 child session + 深度门禁、request_user_input 回答回填、
  prompt 组合。

M7 已知边界：

- grok conversation adapter 没有 custom-tool wire；`apply_patch` 在发送前降级为
  `{"input": string}`，不是 OpenAI Responses 的 custom tool 形态。
- adapter 不支持 namespace 原样下发；多代理/用户输入工具使用扁平名（`spawn_agent` 等），
  不暴露 `multi_agent_v1__spawn_agent` 这类拍平后的名字。
- `update_plan` 不落独立 UI 面板；只校验并交给 host。
- Linux 沙箱要求系统 `bwrap`，缺失时命令 fail closed；域名 allowlist 代理尚未实现，
  配置了 `network_allow` 的 Linux 命令会 fail closed。
- `unreadable_globs` 只在 macOS seatbelt 生效；Linux 仍是整盘只读。
- 网络代理只支持 HTTP CONNECT/absolute-form；不识别代理环境变量的客户端无法出网。
- Windows 未实现沙箱；沙箱模式 fail closed。
- `request_permissions` 只有二元审批（全部批准/拒绝），没有 codex 的子集授权 UI；
  批准后是 session 级授权，后续命令不再重复申请。
- `apply_patch` 已支持 cwd 与 `writable_roots` 内的绝对路径，并用 `O_NOFOLLOW` 消除最终分量竞态；
  不是 OS 沙箱。
- 子代理 `fork_turns=all` 以父会话文本上下文前缀近似，不复制 provider 内部 thread items。

## 2.7 M8 清单与边界（依赖替换）

已完成：

- **MCP**：`openbot-mcp` 的 `rpc.rs`/`protocol.rs` 删除；stdio 启动、JSON-RPC、initialize、
  分页、超时、取消、通知全部交给 `rmcp 3.12.1`。保留 `catalog.rs`（`mcp__server__tool` 命名、
  64 字节哈希、risk、ContentBlock→ContentPart、输出预算）和 `error.rs` 的降级分类。
  安全边界保留：`env_clear + 白名单`、stderr drain、子进程随 transport Drop 回收。
- **A2A**：wire 类型、Agent Card、JSON-RPC、错误码改为 `a2a-lf 0.4.3`（A2A v1）；
  `-32002/-32003` 不再被占用；TaskState/Role/Part 使用 ProtoJSON 形状；流式使用
  `StreamResponse` 字段存在性 union。`service/status/stream` 只保留 SessionLog→Task 投影。
- **apply_patch**：新增 `seek_sequence` 与 `text_file`，逐字移植 codex；匹配支持 rstrip/trim/
  Unicode 标点归一与 EOF-first，混合行尾按行保留；parser 增加 `context_line_indices`。
- **小件**：`view_image` 用 `base64` crate；PTY 用 `nix::pty::openpty`；ID 用 UUIDv7；
  skills frontmatter 用 `serde_yaml`；admin token 用 `subtle` 常量时间比较；
  exec 输出缓冲改为头+尾+omitted marker；registry 统一消费 `max_output_bytes`。
- **重试**：`retry_after_or_backoff` 移植 grok；优先 `Retry-After`（clamp 30s），否则指数退避 ±20% 抖动。
- **工具 schema**：`spawn_agent` 必填 `task_name`（`[a-z0-9_]`），与 codex v2 对齐；
  `exec_command` 保持 codex schema；`prefix_rule` 只进审批参数，不持久化规则。
- **seatbelt**：补齐 codex `.sbpl` 中的 sysctl、OpenMP shm、network routetable 规则；
  `unreadable_globs` 直接移植 codex `seatbelt_regex_for_glob`（brace/字符类/`**/`/子树）；
  bwrap 补 `--unshare-user`。
- **进程输出**：`exec_command` 退出后的固定 10ms sleep 换成 reader drain 门闩（最多 100ms），
  reader 跨 read 边界保留不完整 UTF-8；淘汰按 session 启动时间而不是字符串排序。
- **二轮扫描顺手修**：view_image 用 `infer` 做 magic sniff 并拒绝扩展名/内容不一致，
  删除无效的 `detail` 参数；proxy header 用 `httparse`；JS host state 改用 Boa `Context::insert_data`；
  supervisord 用 `nix::kill`；A2A 区分 PARSE_ERROR/INVALID_REQUEST、10MB body limit、
  `subtle` 常量时间比较。

边界：

- MCP 行上限采用 rmcp 默认 16 MiB（OpenBot 原为 8 MiB）；仍有界，不再维护自定义 reader。
- A2A 只实现 v1；v0.3 的 `taskId` 仅作为 GetTask/CancelTask 入参别名。
- `SendMessage` 仍是立即返回 submitted；`returnImmediately` 的阻塞语义未实现。
- `exec_command` 暴露 `prefix_rule` 但不持久化；`request_permissions` 仍是二元审批。
- 未使用 `a2a-server-lf` 的 handler/router；Axum 路由、鉴权、限流保留 OpenBot 实现。
- view_image 只做 magic sniff 与扩展名一致性校验，不做解码/resize/sanitize（未引入 `image`）。
- 二次扫描仍剩余：`exec_session` 的 25ms `try_wait` 轮询、三份 JSONL 扫描/截断去重、
  `SessionActor/BotActor` 未接 kameo `spawn_link`/`on_link_died`、gateway/A2A 的 replay+live 去重、
  `config.rs` env helper 去重、`patch_parser` 未整体 vendor codex parser。

## 3. 架构偏差（需在后续阶段收敛）

| 偏差 | 现状 | 收敛计划 |
|---|---|---|
| `core` 依赖 `openbot-model` | 事件需要权威 `ModelResponse` | 保持纯数据依赖；不引入 tokio/IO |
| 无 `openbot-api` crate | DTO 在 core/actors | M2 抽出 service trait 与 DTO |
| Session 恢复粒度 | 全量 replay + 目录记录 | M4 加 snapshot、投影、schema 版本门禁 |
| Tool 形态 | `exec_command`/`write_stdin` + freeform `apply_patch`；adapter 不支持 custom tool 时降级为 JSON `{"input"}` | 保持 codex 名称/参数；在 adapter 层显式记录 `Diagnostic::Degraded` |
| 审批 resolver | oneshot + actor timer | M2 接 UI/A2A 时增加 deadline 展示与审计 |
| 归档 | 停止 actor + 写 `SessionArchived` | M4 drain/restore 与目录状态对齐 |
| MCP 连接粒度 | 组合根启动期按默认 Agent 配置连接，进程内共享 | M6 后续加 per-session 隔离与 `McpScope` |
| code mode 嵌套审批 | 一次 exec 批准覆盖 allowlist 内所有嵌套调用 | 后续接入逐工具审批与风险提示 |

## 4. 下一阶段

| 阶段 | 交付 | 退出条件 |
|---|---|---|
| M2 | Bot + memory + 路由绑定 + 派发（已完成） | Bot 重启不丢上下文；2 轮上限；快路径/回退 |
| M3 | A2A server + Agent Card + TaskStore（已完成） | task↔turn、INPUT_REQUIRED、幂等、断线回放 |
| M4 | 恢复 + drain + supervisord + schema 版本（已完成） | kill -9 恢复；升级后补事件；旧日志 replay |
| M5 | kameo remote + NodeActor + EventSink（显式 placement 与远端命令/事件代理已完成） | 远端订阅不丢终态；分区 Unreachable；重复命令幂等 |
| M6 | MCP + skills + boa code mode + 完整 UI（MCP/skills/code mode 接线、UI 最小切片已完成；UI 扩展待做） | 降级/预算终止可测；安全测试通过 |
| M7 | codex 工具层对齐（已完成）：exec_command/write_stdin、freeform apply_patch、plan/view_image、子代理、权限、seatbelt/bwrap、codex prompt | 工具 schema golden、沙箱写入边界、子代理真实 session + 深度门禁 |
| M8 | 依赖替换（已完成）：MCP→rmcp 3.12、A2A→a2a-lf 1.0、apply_patch 算法抄 codex、pty/uuid/serde_yaml/base64/subtle/head-tail 替换、grok retry 退避 | 全量 fmt/clippy/test 通过；A2A v1 wire golden、apply_patch 宽容匹配/混合行尾、重试 Retry-After |

不跳阶段：M4 之前不做 M5；单机数据面不稳定不做分布式。

前端：服务端当前内嵌原生 HTML UI（会话列表、流式对话、审批、详情），并由
`openbot-server/tests/ui_browser_e2e.rs` 用真实 Chrome 验证；根目录 `package.json` +
`pnpm-workspace.yaml` 管理组件库 workspace，`packages/ui` 采用 React 19 + Vite 8 +
Tailwind CSS 4 + Storybook 11，`packages/app` 仍是 React 宿主占位。

## 5. 开放问题

这些不阻塞 M2，但需要在对应阶段拍板：

1. **默认存储**：per-session 分段文件 vs 单 WAL（SQLite/redb）？当前是每 session 单 JSONL，M4 前用基准决定 snapshot 策略。
2. **A2A gRPC binding**：M3 只做 JSON-RPC/SSE，gRPC 是否 M5 后？
3. **多租户**：v1 是否只做单租户 + 预留字段？
4. **Code mode 信任级别**：模型生成脚本默认 in-process 还是 subprocess？
5. **Agent 升级 UX**：active session 是否允许显式升级，还是只能新 Session？
6. **远程放置**：v1 已支持显式 placement；自动选择/迁移是否进入 v2？
7. **Prompt 对齐粒度**：逐字复制 codex 提示词，还是按模型族重写？

## 6. 复现命令

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --release -p openbot-core --example bench

# 真实 provider
export DEEPSEEK_API_KEY=...
OPENBOT_WORKSPACE=/tmp/openbot-ws OPENBOT_DATA_DIR=/tmp/openbot-data \
  cargo run -p openbot-server
```

HTTP/SSE 契约见 [README.md](../README.md) 与 `openbot-gateway/src/routes.rs`。
