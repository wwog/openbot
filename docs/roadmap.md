# OpenBot 实现路线

> 目标架构见 [ARCHITECTURE.md](./ARCHITECTURE.md)。本文只放阶段、验收、证据和开放问题，不定义最终架构。

## 0. 当前状态（2026-12-07）

M0 + M1 已落地：

- `openbot-core`：类型化 id、AgentSpec/SessionSpec、durable 事件、Turn 状态机、TurnOutcome、审批策略。
- `openbot-model` + `openbot-model-grok`：协议层（此前已完成）。
- `openbot-store`：每 session append-only JSONL、seq 连续性校验、尾部半条截断恢复、目录记录。
- `openbot-tools`：Tool 契约、registry、`shell`、`apply_patch`、超时/取消/panic 隔离/输出截断。
- `openbot-actors`：Supervisor、AgentActor、SessionActor、SessionWriter、TurnWorker、审批 resolver、恢复。
- `openbot-gateway`：HTTP + SSE + 内嵌最小 UI；`id=seq`、`Last-Event-ID`、lagged 断开回放。
- `openbot-server`：组合根、env 配置、bin。
- `openbot-testkit`：脚本化模型（文本、工具、挂起、流错误、preflight 错误、panic）。

门禁状态：

- `cargo fmt --all --check`：通过。
- `cargo clippy --workspace --all-targets -- -D warnings`：通过。
- `cargo test --workspace`：239 passed（含 4 个 server 端到端、10 个 gateway、52 个 actors、golden 契约）。
- 微基准（本机 release）：turn 全迁移 73.1 ns/op；事件 serde 往返 731.9 ns/op。
- 本机 HTTP 粗测：创建 session p99 1.23ms（60 次）；in-process `Accepted` p99 1.16ms（测试 `enqueue_accepted_p99_stays_within_memory_slo`）。
- 未实现 `Strict` 模式（commit 后才 Accepted）；当前是 Balanced：Accepted 先于 durable commit。

真实 provider smoke（DeepSeek Chat）：

- 文本流式：`TurnCompleted`、usage、TTFT 指标正常。
- 工具往返：`shell` 调用 → `ToolResult` → 第二轮模型 → 完成。
- 审批：`OPENBOT_APPROVAL=always` 下 UI 展示风险/参数/超时，允许后工具执行并完成。
- UI：会话历史、流式文本、工具卡、审批卡、取消按钮均可用。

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
| golden：事件 JSON / 工具 schema / AgentSpec hash | `event_test.rs`、`shell_test.rs`、`apply_patch_test.rs`、`spec_test.rs` | 通过 |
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

## 3. 架构偏差（需在后续阶段收敛）

| 偏差 | 现状 | 收敛计划 |
|---|---|---|
| `core` 依赖 `openbot-model` | 事件需要权威 `ModelResponse` | 保持纯数据依赖；不引入 tokio/IO |
| 无 `openbot-api` crate | DTO 在 core/actors | M2 抽出 service trait 与 DTO |
| Session 恢复粒度 | 全量 replay + 目录记录 | M4 加 snapshot、投影、schema 版本门禁 |
| Tool 形态 | `shell`/`apply_patch` 统一 JSON function | 接 freeform 时由 adapter 降级并记录 `Diagnostic::Degraded` |
| 审批 resolver | oneshot + actor timer | M2 接 UI/A2A 时增加 deadline 展示与审计 |
| 归档 | 停止 actor + 写 `SessionArchived` | M4 drain/restore 与目录状态对齐 |

## 4. 下一阶段

| 阶段 | 交付 | 退出条件 |
|---|---|---|
| M2 | Bot + memory + 路由绑定 + 派发 | Bot 重启不丢上下文；2 轮上限；快路径/回退 |
| M3 | A2A server + Agent Card + TaskStore | task↔turn、INPUT_REQUIRED、幂等、断线回放 |
| M4 | 恢复 + drain + supervisord + schema 版本 | kill -9 恢复；升级后补事件；旧日志 replay |
| M5 | kameo remote + NodeActor + EventSink | 远端订阅不丢终态；分区 Unreachable；重复命令幂等 |
| M6 | MCP + skills + boa code mode + 完整 UI | 降级/预算终止可测；安全测试通过 |

不跳阶段：M4 之前不做 M5；单机数据面不稳定不做分布式。

## 5. 开放问题

这些不阻塞 M2，但需要在对应阶段拍板：

1. **默认存储**：per-session 分段文件 vs 单 WAL（SQLite/redb）？当前是每 session 单 JSONL，M4 前用基准决定 snapshot 策略。
2. **A2A gRPC binding**：M3 只做 JSON-RPC/SSE，gRPC 是否 M5 后？
3. **多租户**：v1 是否只做单租户 + 预留字段？
4. **Code mode 信任级别**：模型生成脚本默认 in-process 还是 subprocess？
5. **Agent 升级 UX**：active session 是否允许显式升级，还是只能新 Session？
6. **远程放置**：v1 只支持显式 placement，还是自动选择？
7. **UI 技术栈**：只定事件契约，前端框架后定；当前是原生 HTML/JS。
8. **Prompt 对齐粒度**：逐字复制 codex 提示词，还是按模型族重写？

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
