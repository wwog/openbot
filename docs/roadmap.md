# OpenBot 实现路线

> 目标架构见 [ARCHITECTURE.md](./ARCHITECTURE.md)。本文只放阶段、验收、证据和开放问题，不定义最终架构。

## 0. 当前状态（2026-12-07）

M0 + M1 + M2 + M3 + M4 + M5 + M6 + M7 + M8 + M9 已落地；M10（Bot 主体化）文档已落地，代码待实施：

- `openbot-core`：类型化 id、AgentSpec/SessionSpec、durable 事件、Turn 状态机、TurnOutcome、审批策略。
- `openbot-model` + `openbot-model-grok`：协议层（此前已完成）。
- `openbot-store`：每 session append-only JSONL、seq 连续性校验、尾部半条截断恢复；
  SQLite 目录（会话名/项目/状态，`data/openbot.db`）与旧 `record.json` 自动导入。
- `openbot-tools`：Tool 契约、registry、超时/取消/panic 隔离/输出截断；codex 工具集
  `exec_command`/`write_stdin`/`apply_patch`/`update_plan`/`view_image`/子代理/权限；
  平台沙箱 crate（macOS Seatbelt / Linux bwrap+Landlock / Windows MXC+AppContainer）与 codex 命令安全白名单。
- `openbot-actors`：Supervisor、AgentActor、SessionActor、SessionWriter、TurnWorker、审批 resolver、恢复。
- `openbot-gateway`：HTTP + SSE API 边缘（不再内嵌 HTML，根路径 404）；`id=seq`、`Last-Event-ID`、lagged 断开回放。
- `openbot-server`：组合根、config.json/models.json 配置、bin。
- 模型配置（2026-12-08）：`models.json` 为供应商/模型/默认值唯一来源（明文 key，0600，
  1s mtime 热更新，先构建快照再原子替换）；`config.json` 承载 agent/limits/security/mcp/
  skills/codeMode/a2a；无 key 可启动但采样给出可读错误；会话级模型切换只影响下一个 turn，
  失效模型回退默认并落 `SessionModelChanged`。
- `openbot-testkit`：脚本化模型（文本、工具、挂起、流错误、preflight 错误、panic）。
- Bot（M2）：`BotSpec/BotDecision`、`ConversationStore/BindingStore`（内存+文件）、
  `BotActor` Ingest 队列、`emit_decision` 结构化路由、2 轮硬上限、fallback、dispatch/ensure_session、
  显式 session 快路径、Supervisor `RegisterBot/EnsureBot` 接线、HTTP/SSE 入口。
- Memory（M2）：`MemoryStore` scope/provenance/recall/write，内存+文件实现；按 scope 分目录落
  `facts.jsonl`/`MEMORY.md`/`memory_summary.md`；Bot 记忆常开自动召回，项目可选开启后项目会话注入
  Project scope；`remember` 与 turn 显式偏好抽取写入 provenance。
- A2A（M3）：Agent Card、JSON-RPC `SendMessage/GetTask/CancelTask`、TaskStore
  task↔turn/session/messageId 映射与幂等、INPUT_REQUIRED/COMPLETED/CANCELED/FAILED 状态映射、
  HTTP `/.well-known/agent-card.json` + `POST /a2a`、文件 TaskStore；`SendStreamingMessage/SubscribeToTask`
  的 SSE 帧、`id=seq`、`Last-Event-ID` 回放。
- 恢复/drain（M4）：Supervisor drain ack、Session 拒绝新输入/取消队列/到期取消 active/writer flush；
  kill -9 后尾部半条截断、in-flight turn 置 Interrupted、文件日志重启恢复；事件 schema v3 写入门禁、
  v1/v2 日志 upcast 后 replay；`openbot-supervisord` 子进程监督、健康检查、PID、异常重启、
  SIGHUP drain+restart、SIGTERM drain+退出；`/admin/drain`、`/admin/status` Bearer 保护。
- Node/remote（M5）：NodeActor 状态机（Connecting/Ready/Unreachable/Draining/Stopped）、
  心跳租约、command_id 幂等缓存、EventSink 批量回传按 seq 去重、终态批次失败重试直到 ack；
  kameo remote wire actor（`openbot.node`）、`KameoNodePeer`、`SupervisorNodeService`；
  server `OPENBOT_REMOTE_LISTEN` 可选注册。

- Bot 主体化（M10.0 文档 + M10.1–M10.5 已落地）：
  `BotProfile/BotRegistry`、SQLite v2、CRUD/发现卡、level/visibility/scope、
  Profile Bot 只读 turn（发现/Session 搜索/记忆/委派/Bot-to-bot）、链级 hops/fanout/turns/cost/deadline、
  `parent_stopped`、per-turn stop、Session owner/template/审批、Bot tab UI；旧 `emit_decision` 路由保留兼容。
  详见 [BOT.md](./BOT.md)。
- Bot 边界收敛（2026-12-08，review P0/P1）：
  - Session ownership：`dispatch_owned` 在 Supervisor 边界复核 `SessionOwner::Bot`；
    `session_search` 与 turn 上下文只读 `list_owned_sessions`，不再暴露其他 owner 的 Session；
    `/api/sessions` 默认过滤 bot-owned Session，Bot tab 走 `/api/bots/{bot_id}/sessions`。
  - Thread ownership：SQLite `bot_threads` 参与者目录落地；消息/历史/SSE/stop 都要求
    `(bot_id, thread_id)` 参与者匹配；用户线程 id 固定为 `ui_{bot_id}`；Bot-to-bot 自动改投
    这一对 Bot 的 DM 线程，避免把用户↔Bot 线程变成三方线程。
  - 链级 total：`ChainLedger` 按 root_turn 单点分配 turns/fanout/cost，兄弟消息不再各自只算 +1；
    预算取首次 hop 快照，后续 hop 不能放宽。
  - 审批策略：`resolve_session_approval` 同时受 risk 与 `SessionTemplate.approval` 约束；
    `request_user_input` 是沟通通道，approve 必须带 reason（用户回答）。
  - 生命周期：stop/失败/回复竞争同一终态闸门，durable 终态只写一次；actor 停止时
    active 与 queued turn 都写 `TurnStopped`，不再静默丢队列。
  - Durable BotThread 日志：`bot_threads/{thread_id}/events.jsonl` append+fsync，
    seq 由 SQLite `last_seq` 分配；事件含 ThreadStarted/MessageAppended/TurnQueued/
    TurnStarted/BotAction/TurnCompleted/TurnFailed/TurnStopped/ParentStopped/ChainLimitReached；
    `GET /api/bots/{bot_id}/threads/{thread_id}/log?after=` 可回放。
  - 已知未收敛：旧 `emit_decision` 路由仍是未过滤的兼容路径；SSE 尚未按 `Last-Event-ID`
    从日志补齐（日志回放走 `/log`）；chain ledger 只在进程内，重启后链计数从新消息重建；
    BotTurn 崩溃恢复（启动时把未完成 turn 标 Interrupted）尚未实现；Session 审批仍只在
    Bot 下一次 turn 注入 pending approvals，不会主动触发 Bot turn。

门禁状态：

- `cargo fmt --all --check`：通过。
- `cargo clippy --workspace --all-targets -- -D warnings`：通过。
- `cargo test --workspace`：659 passed（含 M10 Bot registry/profile/chain/审批/ownership/durable log/UI e2e；
  server/进程端到端、a2a、gateway、actors 子代理/用户输入、seatbelt 写入边界、apply_patch、
  工具 golden schema）。
- 微基准（本机 release，最近 3 次）：turn 全迁移 51.3–64.4 ns/op；事件 serde 往返
  749.5–766.4 ns/op（多次运行有波动；未观察到稳定回归）。
- 本机 HTTP 粗测：创建 session p99 1.23ms（60 次）；in-process `Accepted` p99 1.16ms（测试 `enqueue_accepted_p99_stays_within_memory_slo`）。
- 未实现 `Strict` 模式（commit 后才 Accepted）；当前是 Balanced：Accepted 先于 durable commit。

真实 provider smoke（DeepSeek Chat）：

- 文本流式：`TurnCompleted`、usage、TTFT 指标正常。
- 工具往返：`shell` 调用 → `ToolResult` → 第二轮模型 → 完成。
- 审批：`config.json` 的 `agent.approval=always` 下 UI 展示风险/参数/超时，允许后工具执行并完成。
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
- MemoryStore scope/provenance/recall/write；Bot 自动召回，`remember` 写入来源（bot/message/model）；
  `ProjectRecord.memory_enabled` 控制项目会话的 Project scope 注入与写入；注入摘要按字符预算截断。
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
- Server 接线：`config.json` 的 `mcp` → AgentSpec；启动期并行连接并按配置顺序注册工具；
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
- server 接线：`config.json` 的 `skills.roots` → SkillPolicy；`ContextBuilder` 每轮注入元数据索引；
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
- server 接线：`config.json` 的 `codeMode` → exec 注册；嵌套 registry 只含显式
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
  审批卡新增回答输入框；Codroid 三栏 UI 中同样按 `tool_name` 渲染必填回答框，
  空答案不能提交，答案经 `resolveApproval(reason)` 回填。
- 系统提示词：`openbot-server/src/prompts/codex_default.md` 逐字复用 codex default；
  sandbox/approval 文本按 codex permissions 模板组合。
- 测试：exec_command 输出/退出码/中断续接/取消、seatbelt 写入边界、apply_patch 覆盖/顺序、
  工具 golden schema、子代理真实 child session + 深度门禁、request_user_input 回答回填、
  prompt 组合；seatbelt 拒绝同时识别 EPERM（Operation not permitted）与 EACCES（Permission denied），
  覆盖“新建文件被拒”的平台差异。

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
- `exec_command` 暴露 `prefix_rule`，批准后只缓存为 session 级命令前缀；`request_permissions` 仍是二元审批。
- 未使用 `a2a-server-lf` 的 handler/router；Axum 路由、鉴权、限流保留 OpenBot 实现。
- view_image 只做 magic sniff 与扩展名一致性校验，不做解码/resize/sanitize（未引入 `image`）。
- 二次扫描仍剩余：`exec_session` 的 25ms `try_wait` 轮询、三份 JSONL 扫描/截断去重、
  `SessionActor/BotActor` 未接 kameo `spawn_link`/`on_link_died`、gateway/A2A 的 replay+live 去重、
  `config.rs` env helper 去重、`patch_parser` 未整体 vendor codex parser。

## 2.8 M9 清单与边界（平台沙箱 + 目录数据库）

已完成：

- **三个平台 crate**（不再把策略文本塞在 `openbot-tools`）：
  - `openbot-sandbox-mac`：Seatbelt 独立实现，`policies/*.sbpl` 与 codex 同源；
    支持全盘读 + unreadable glob deny、writable root 锚点保护、proxy 端口放行、fcntl/TIOCSCTTY deny；
    真实 `sandbox-exec` 用例覆盖“写 workspace 内成功 / 写 HOME 被拒 / glob 读被拒”。
  - `openbot-sandbox-linux`：bwrap argv 生成（ro-bind + 写 bind + netns + cap-drop + die-with-parent），
    unreadable glob 用 tmpfs/`/dev/null` mask；`openbot-linux-sandbox` helper 在 bwrap 内补 seccomp，
    bwrap 缺失时用 Landlock + no_new_privs + 断网 seccomp 兜底；跨 target `cargo check` 通过。
  - `openbot-sandbox-win`：MXC `ContainerRequest` 后端（feature `mxc`，映射 fs/network）；
    probe 不可用或未启用 feature 时退到每命令 AppContainer：独立 profile/SID、ACL grant/deny、
    Job `KILL_ON_JOB_CLOSE`、继承 stdio；Windows target `cargo check` 通过。
- **统一契约**：`openbot-core::sandbox` 定义 `SandboxType/SandboxRequest/SandboxCommand/SandboxNetwork/
  SandboxError/detect_denial`；`openbot-tools` 只按 target 引入对应 crate。
- **命令安全**：`openbot-tools::command_safety` 移植 codex `is_known_safe_command` 与
  `is_dangerous_command`（含 sudo/env/trap/shell -lc 包装递归、深度上限、tree-sitter bash 纯词解析）；
  worker 在审批前评估，危险命令 + `approval=never` 直接拒绝；用户批准后缓存非危险命令前缀。
- **目录数据库**：`openbot-store::SqliteStore`（rusqlite bundled，WAL）实现 `SessionRecordStore`
  与 `ProjectStore`；schema v1（projects/sessions + 索引 + FK SET NULL）；旧 record.json 启动导入；
  gateway 增加 `/api/projects` CRUD、`POST /api/sessions` 的 `name/project_id`、
  `GET /api/sessions?project_id=` 过滤。

边界：

- Windows `tty=true` 未实现（显式返回 Unsupported）；网络 allowlist 在 Windows fail closed。
- Windows AppContainer 后备不按 CPU/内存/进程数限额；MXC 遇到这些限额显式拒绝而不是静默忽略。
- Linux 的域名 allowlist 仍未实现；helper 的 Landlock 读限制是“全盘读 + 写 allowlist”。
- Linux 真实 bwrap/Landlock 用例需要 Linux runner；本机只做了交叉编译检查。
- SQLite 只做目录索引，不是 transcript/snapshot 读模型；事件日志仍是唯一真相源。
- 会话重命名走 `PATCH /api/sessions/{id}`；直接改库仍不属于支持路径。

## 2.9 M10 清单与边界（Bot 主体化）

M10.0 已完成（文档）：

- 新增 [BOT.md](./BOT.md)：Bot 是自持只读认知主体，Session 是有写执行资产；
  BotThread/BotTurn 独立于 Session；level/visibility/scope；Bot 记忆常开、Session 记忆默认关；
  Session owner/Template；Bot 级审批中介；per-turn stop + 派生通知；无 `@`、无群聊（未来）。
- `ARCHITECTURE.md` 已同步 Bot 摘要与跨层不变量：`BotThread ≠ Session`、
  `Session owner ≠ 生命周期`、BotThread 事件单写 + seq、Bot 只读边界。

M10.1 + M10.2 + M10.3 + M10.4 已完成：

- `BotProfile/BotCard/BotRecord/BotVisibility/BotLevel/BotScope/DiscoveryCard/SessionTemplate`
  进入 `openbot-core`；内容哈希、校验、发现卡投影。
- `BotRegistry`（内存 + SQLite schema v2 `bots/bot_threads`）与 v1→v2 迁移；
  CRUD/列表/读取/发现卡/记忆读取 API；level/visibility/scope 过滤。
- `ProfileBotActor` 按 `(bot_id, thread_id)`；只读工具
  `bot_search/session_search/remember/dispatch_session/send_bot_message`；
  Bot 记忆 scope；per-turn stop（默认停派生 Session）；SSE；线程消息历史。
- Bot-to-bot 消息按 visibility + level 服务端校验；被拒 target 不创建 turn。
- 链级限制：`max_chain_hops/turns/fanout`、`max_fanout_per_turn`、`max_chain_cost`、
  `chain_deadline_ms`；`ChainEnvelope` 随消息传播，发送方与接收方双重校验。
- stop 时向派生 Bot turn 发送 `parent_stopped` 通知（不自动取消）；派生 Session 默认级联停止。
- Session owner 类型化：`SessionOwner::{User, Project, Bot, System}`；Bot 派发写 `Bot`，
  项目会话写 `Project`，`SessionInfo`/`SessionRecord` 持久化。
- SessionTemplate 装配：以 `BotProfile.agent` 为 base 派生 `bot_template_{bot}` AgentSpec，
  覆盖 approval/sandbox/limits、加入模板 plugins；通过 Supervisor `RegisterAgent` 注册。
- Bot 级审批中介：context 注入 pending approvals；`session_approvals` 读取；
  `resolve_session_approval` deny 任意 owned approval、approve 仅 Low risk；更高风险走原审批入口。
- Bot tab：列表/创建/对话/tool 卡/停止/记忆；真实 Chrome e2e 覆盖创建与对话。
- 启动时播种默认 BotProfile（`OPENBOT_BOT_ID/NAME/SOUL/DESCRIPTION`）。
- 旧 `BotSpec/emit_decision` 路由仍保留为 deprecated 兼容路径。

M10 后续项（仍属 v1，不阻塞当前实现）：

- SSE `Last-Event-ID` 从 BotThread 日志补齐（当前 `/log` 可回放，实时 SSE 只走 bus）。
- Bot Profile 更新/版本 HTTP API（registry 已支持多版本，API 目前只创建 v1）。
- 向量检索后端（先做可插拔接口；生产 embedding/索引依赖待定）。

代码切片：

| 切片 | 交付 | 退出条件 |
|---|---|---|
| M10.1 ✅ | BotProfile/Registry、SQLite schema v2（bots/bot_threads）、发现卡、CRUD/读取、level/visibility/scope 过滤 | 创建→重启→读取；409 版本冲突；过滤正确；旧路由兼容 |
| M10.2 ✅（基础） | BotTurn 调度、只读工具面、Bot 记忆、per-turn stop、线程消息/SSE | 脚本模型跑通；写/exec 不可见；stop 生效；Accepted p99 不退化 |
| M10.3 ✅ | Bot-to-bot 消息、发现搜索、visibility/level 校验、链级 hops/turns/fanout/cost/deadline、parent_stopped | 低 level 不能向高 level 发起；private/scope 不可见；链上限触发；停止通知派生 turn |
| M10.4 ✅ | Session owner 类型化、SessionTemplate 派生 Agent、Bot 拉起 Session、Bot 级审批中介（Low risk + template policy，任意 deny，user input 需 reason） | owner 持久化；owner 外派发被拒；审批链路可审计；user/project Session 原审批不回归 |
| M10.5 ✅ | Bot tab：列表/创建/对话/工具卡/停止/记忆；浏览器 e2e | 创建/读取/对话/停止/层级可见性；Chrome e2e 通过 |

边界：

- v1 不做 `@`、群聊、AI 创建 Bot、Bot 管理权限、chain-level stop。
- 向量检索先做可插拔接口 + 测试用确定性 embedding；生产后端需单独确认依赖。
- BotProfile 升级默认只影响新 thread；active thread 是否允许显式升级仍开放。
- 旧 `/api/bots/{conversation}/...` 路由保留 deprecated 兼容，M10.5 后移除。

## 3. 架构偏差（需在后续阶段收敛）

| 偏差 | 现状 | 收敛计划 |
|---|---|---|
| `core` 依赖 `openbot-model` | 事件需要权威 `ModelResponse` | 保持纯数据依赖；不引入 tokio/IO |
| 无 `openbot-api` crate | DTO 在 core/actors | M2 抽出 service trait 与 DTO |
| Session 恢复粒度 | 全量 replay + SQLite 目录；无 snapshot/transcript 投影 | 后续加 snapshot、投影、schema 版本门禁 |
| Tool 形态 | `exec_command`/`write_stdin` + freeform `apply_patch`；adapter 不支持 custom tool 时降级为 JSON `{"input"}` | 保持 codex 名称/参数；在 adapter 层显式记录 `Diagnostic::Degraded` |
| 审批 resolver | oneshot + actor timer | M2 接 UI/A2A 时增加 deadline 展示与审计 |
| 归档 | 停止 actor + 写 `SessionArchived` | M4 drain/restore 与目录状态对齐 |
| MCP 连接粒度 | 组合根启动期按默认 Agent 配置连接，进程内共享 | M6 后续加 per-session 隔离与 `McpScope` |
| code mode 嵌套审批 | 一次 exec 批准覆盖 allowlist 内所有嵌套调用 | 后续接入逐工具审批与风险提示 |
| Bot 仍是路由器 | 旧 `BotSpec` + `emit_decision` 路由仍保留；新 `ProfileBotActor`/Bot tab/审批中介已落地 | M10 后移除旧路由；后续项见 2.9 |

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
| M9 | 平台沙箱 crate + 命令安全白名单 + SQLite 目录（已完成本机部分）：sandbox-mac/linux/win、is_known_safe_command、sessions/projects 表与 API | macOS 真实 seatbelt 用例通过；Linux/Windows target check 通过；SQLite 并发/重启用例通过；Windows PTY/网络 allowlist 边界显式记录 |
| M10 | Bot 主体化（M10.0–M10.5 已落地）：BotProfile/Registry、Profile Bot 只读 turn、Bot-to-bot/链级限制、Session owner/Template/Bot 级审批、Bot tab UI | 创建/读取/调度/权限/层级/UI 已可跑；后续项见 2.9 |

不跳阶段：M4 之前不做 M5；单机数据面不稳定不做分布式。

前端：服务端只提供 HTTP/SSE API，不再内嵌 HTML，根路径返回 404。默认 UI 是
`packages/app`（React 19 应用层：协议交互 + Hook + 数据传递）+ `packages/ui`
（组件层，每个组件有 Story；React 19 / Vite 8 / Tailwind 4 / Storybook 11），
由 `apps/desktop` Electron 外壳加载，渲染层用 Vite 8 构建。分层门禁见
`scripts/check-architecture.mjs`，浏览器证据见 `docs/verification/2026-12-08.md`。

UI 已迁移 Codroid 设计系统（`packages/ui/src/codroid`，以 `Codroid` 命名空间导出）：
左侧会话/项目列表、中间会话、右侧可开合的会话面板；面板默认隐藏，从项目页打开
会话时以路由栈叠加在项目页之上。网关对 `Origin: null`（file://）与 localhost
提供 CORS，供 Electron 渲染层和 Vite 开发页直接访问。

## 5. 开放问题

这些不阻塞 M2，但需要在对应阶段拍板：

1. **默认存储**：事件仍是 per-session JSONL；目录/名称/项目已进 SQLite（`data/openbot.db`）。transcript/snapshot 是否也进 SQLite 待基准决定。
2. **A2A gRPC binding**：M3 只做 JSON-RPC/SSE，gRPC 是否 M5 后？
3. **多租户**：v1 是否只做单租户 + 预留字段？
4. **Code mode 信任级别**：模型生成脚本默认 in-process 还是 subprocess？
5. **Agent 升级 UX**：active session 是否允许显式升级，还是只能新 Session？
6. **远程放置**：v1 已支持显式 placement；自动选择/迁移是否在当前 v1 做？
7. **Prompt 对齐粒度**：逐字复制 codex 提示词，还是按模型族重写？
8. **Bot 向量后端**：embedding/索引依赖选型（sqlite-vec/usearch/外部服务）？先做可插拔接口。
9. **Bot Profile 升级**：active BotThread 固定版本，还是允许显式升级？当前默认固定。
10. **多 Bot 群聊**：未来 multi-party thread 的 turn ownership/ordering 如何定义？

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
