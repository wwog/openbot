# OpenBot 架构设计

> 版本：v0.1（设计冻结候选）  
> 状态：未开工；本文是唯一架构文档  
> 目标：Actor 编排的 Rust Agent SDK，模型协议复用 grok-build，工具/提示词对齐 codex-rs，A2A 作为 agent 边界，附带 Web UI。

---

## 目录

1. 目标与非目标
2. 设计原则
3. 术语与所有权
4. 总览
5. 核心对象
6. 命令与消息
7. 关键流程
8. Turn 契约
9. 事件、日志与一致性
10. 存储
11. 安全
12. 性能
13. 协议
14. codex-rs 对齐
15. 上下文规则
16. 扩展点
17. 代码结构
18. 配置与部署
19. 可观测性与运维
20. 测试策略
21. 里程碑
22. 已知限制与风险
23. 关键决策
24. 开放问题
25. 附录

---

## 1. 目标与非目标

### 1.1 目标

- **Actor 原生**：用 kameo 组织 Supervisor、Agent、Session、Bot、Node；本地和远端使用同一套语义。
- **可嵌入**：既可作为 Rust SDK 嵌入应用，也可作为独立 server 运行。
- **多模型协议**：OpenAI Chat Completions、OpenAI Responses、Anthropic Messages，直接复用 grok-build 的 sampler，不自己写 HTTP/SSE 协议。
- **代码 Agent 能力**：工具、MCP、skills、审批、沙箱、code mode，工具 schema 与提示词对齐 codex-rs。
- **会话可靠**：append-only 日志、单调序号、崩溃恢复、可回放、可导出。
- **Agent 互联**：A2A v1.0 作为跨进程/跨信任域的边界协议；内部默认 typed actor。
- **Web UI**：流式事件、审批、会话管理、渐进披露、断线重连。
- **性能顶尖**：框架额外开销可测、可控、可回归；token 不落盘、不过网、不进 actor mailbox。

### 1.2 非目标

- 不训练模型、不做推理引擎。
- 不实现通用 BPM/工作流引擎；Turn 只服务 Agent 执行。
- 不做热代码替换；自更新是 drain + 重启 + replay。
- v1 不做自动分布式 failover、不做运行中会话热迁移。
- 不重写 provider SDK；协议层复用 grok-build。
- 不重写 codex CLI/TUI；只对齐工具和提示词契约。
- v1 不做 Zed ACP 编辑器协议；如需要，后续加 adapter。
- 不做完整多租户 SaaS 控制面；但保留租户隔离、配额、审计的原语。

---

## 2. 设计原则

AGENTS.md 的九条在这里落成可执行的架构规则：

| 原则 | 架构落点 |
|---|---|
| 感知延迟 | `Accepted` < 200ms；`TurnStarted`/`ModelRequested` 在 TTFT 前；状态文案包含 phase + 下一步 |
| 乐观 UI | 用户消息带 `client_msg_id`，未 `Committed` 显示“未确认”；队列满/拒绝可回滚；审批不做乐观 |
| 优雅降级 | 模型/工具/MCP/远程/订阅者各自定义降级集合，不是 try/catch 兜底 |
| 渐进披露 | 默认层只给结论、状态、下一步；reasoning、tool trace、raw provider event 默认折叠 |
| 信息气味 | 每个可等待/可取消/可失败的操作都有明确状态和下一步动作 |
| 活性 | 每个循环、等待、重试都有 deadline、预算或取消条件 |
| 无死锁 | actor handler 不 await 外部 IO；禁止 A→B→A 的 ask 链；审批用 resolver，不占 mailbox |
| 线性一致性 | 每 session 单写入点 + 单调 `seq`；turn epoch 围栏；日志是真相源 |
| 空真 | 每个不变量都有能失败的测试：非法迁移、双终态、重复命令、取消竞争、慢盘、断网 |

---

## 3. 术语与所有权

### 3.1 术语

| 术语 | 定义 |
|---|---|
| `AgentSpec` | 不可变、版本化的 Agent 定义：模型、提示词、工具、MCP、skills、限制、安全策略 |
| `AgentRef` | `(agent_id, version)`，Session 按引用固定版本 |
| `AgentActor` | 某 `(agent_id, version)` 的能力宿主：解析、缓存、健康检查 |
| `ResolvedAgent` | 不可变能力快照：model provider、tool catalog、skill index、MCP 配置 |
| `Thread` | 持久会话身份；A2A `contextId`；v1 与 Session 1:1 |
| `Session` | 一次执行绑定：环境、Agent 版本、队列、审批、日志；v1 一个 Thread 一个 active Session |
| `SessionActor` | Session 的 actor；逻辑单写入点；不执行模型/工具 |
| `SessionWriter` | SessionActor 独占的落盘 task：分配 `seq`、group commit、广播 durable 事件 |
| `Turn` | 一次输入到终态的有界执行；不是 actor |
| `TurnProfile` | Turn 的模板：ContextBuilder、Executor、Policy、Store |
| `TurnHost` | Turn 的写入点与回调接口；由 SessionActor 或 BotActor 实现 |
| `BotSpec` | 前台路由 Agent 的定义：模型、章程、记忆范围、可访问目标、预算 |
| `BotActor` | 每 conversation 一个；每条消息重建上下文；不拥有 transcript |
| `SupervisorActor` | 目录 + 生命周期 + 放置 + 排空 |
| `NodeActor` | 远端节点代理：连接、心跳、租约、命令转发、事件回传 |
| `Gateway` | A2A/UI/CLI 协议边缘；无业务状态 |
| `Event` | 会话状态变更；分 durable 与 ephemeral |
| `Approval` | 一次待决审批；resolver + deadline |
| `Artifact` | 大输出/文件；内容寻址存储，事件只存引用 |
| `Memory` | 长期事实；带 scope、provenance、时间 |
| `Skill` | `SKILL.md`：元数据进 prompt，正文按需加载 |
| `MCP` | Model Context Protocol server；工具目录 + 连接 |

**Thread / Session 的关系**：v1 强制 1:1，`thread_id == session_id`，对外只暴露一个 id；内部保留 `ThreadId` 类型，未来支持同一 Thread 迁移到新 Session 时不改客户端协议。

### 3.2 所有权

| 资源 | 所有者 | 引用者 | 可写性 |
|---|---|---|---|
| Agent 定义 | AgentRegistry | AgentActor / Session | 新版本追加，不改旧版本 |
| 会话历史、事件日志 | SessionActor + SessionWriter | Gateway/A2A/远端订阅 | 单写 |
| Thread 读模型 | ThreadStore | Bot/UI/A2A 查询 | 只读投影 |
| 目录、放置 | SupervisorActor | Gateway/Bot/Agent | Supervisor 写 |
| Bot 上下文 | 无 | — | 每条消息重建 |
| 审批 | SessionActor | Gateway/UI/A2A | SessionActor 写 |
| Artifact | ArtifactStore | Turn/Session/UI | 内容寻址，不可变 |
| Memory | MemoryStore | Bot/Session | 按 scope 单写 |
| 密钥 | SecretStore | provider/MCP/A2A | 只读解析，不进事件 |

**基数**：

```text
AgentSpec 1 ── N AgentActor        （版本 × 节点）
AgentSpec 1 ── N Session
Thread    1 ── 1 Session           （v1）
Session   1 ── N Turn              （最多一个 active）
Turn      1 ── 1 A2A Task
Bot       N ── M Session           （只引用）
Supervisor 1 ── N Session/Bot/Node
Node      1 ── N Session           （home 节点）
```

**硬规则**：

- `SessionLog` 是唯一写入；`ThreadStore` 只是投影，禁止双写。
- `AgentActor` 只返回 `Arc<ResolvedAgent>` 快照，不代理每次工具调用。
- Bot/Agent 可以持有 `SessionHandle`，但不拥有 Session 生命周期。
- 只有 Supervisor 能创建/停止/迁移 Session。

---

## 4. 总览

### 4.1 分层

```text
L4 应用      server · web ui · cli · supervisord
L3 协议      a2a · gateway(sse/ws) · admin
L2 编排      supervisor · agent · session · bot · node
L1 能力      model · model-grok · tools · runtime · mcp · skills · memory · store · js
L0 内核      core(ids/spec/event/turn/outcome) · api(service traits)
```

依赖方向只能向下：

- `core` 不依赖 tokio/IO；
- `api` 只放 trait + DTO；
- 能力 crate 依赖 `core/api`，不依赖 actors；
- actors 实现 `api`，依赖能力；
- a2a/gateway 依赖 `api`，不依赖 actors；
- server 是唯一组装具体实现的地方。

### 4.2 Actor 拓扑

```text
A2A / UI / CLI
      │
      ▼
SupervisorActor
 ├─ AgentActor(agent v1)        能力快照 / MCP 健康
 ├─ SessionActor(s1)            日志 / 队列 / turn / 审批 / 订阅
 │    └─ AgentRef(v1)           按 id 引用
 ├─ SessionActor(s2)
 ├─ BotActor(conv A)            无持久上下文
 │    └─ SessionHandle(s1)      调用句柄，不拥有
 └─ NodeActor(peer B)           远端代理
      └─ Remote SessionHandle
```

### 4.3 控制面与数据面

| 面 | 组件 | 职责 | 性能要求 |
|---|---|---|---|
| 控制面 | Supervisor、AgentActor、BotActor、NodeActor | 目录、解析、路由、放置 | 低 QPS，高可靠 |
| 数据面 | SessionWriter、TurnWorker、ModelProvider、ToolExecutor、EventBus | 模型流、工具、日志、广播 | 高吞吐、低尾延迟 |
| 边缘面 | Gateway、A2A、UI | 鉴权、映射、流式 | 无业务状态，可水平扩展 |

**规则**：控制面 actor 不处理 token；数据面不依赖 actor mailbox 做高频转发。

### 4.4 部署形态

1. **嵌入式 SDK**：进程内起 Supervisor，嵌入宿主应用；适合 IDE/桌面/服务内 agent。
2. **独立 Server**：`openbot-server` + Web UI；A2A/HTTP/SSE 对外。
3. **控制面 + Worker**：Supervisor 在控制节点，Session 在 worker 节点；kameo remote。
4. **自更新**：`openbot-supervisord` 管理 server 进程；drain → 换 binary → replay。
5. **多租户**：单进程多 tenant；session/memory/workspace 隔离；配额与审计。

---

## 5. 核心对象

### 5.1 AgentSpec

**负责**：描述一个 Agent 是什么。  
**不负责**：运行、会话状态、工具连接。

```text
AgentSpec {
  id, version, content_hash,
  model: ModelRef,
  prompt: PromptPlanRef,
  tools: ToolPolicy,
  mcp: Vec<McpServerRef>,
  skills: SkillPolicy,
  limits: AgentLimits,
  security: SecurityProfile,
  a2a: Option<A2aExposure>,
  metadata
}
```

规则：

- 不可变；更新 = 新 `version`；旧版本永久可解析。
- `content_hash` 进入事件和日志，保证可复现。
- Session 固定 `(id, version)`；升级必须显式 `UpgradeAgent`，不随 registry 漂移。
- AgentSpec 不存密钥；只存 secret ref。
- 校验在注册时完成：工具名冲突、MCP 配置、prompt 变量、限制合法性。

### 5.2 AgentActor

**负责**：解析并缓存某版本的 `ResolvedAgent`；管理 MCP 健康；提供能力快照。  
**不负责**：会话、turn、工具调用代理、对话上下文。

```text
ResolvedAgent {
  spec: Arc<AgentSpec>,
  model: Arc<dyn ModelProvider>,
  tools: Arc<ToolCatalog>,
  skills: Arc<SkillIndex>,
  mcp: Arc<McpConfig>,
  prompt: Arc<PromptPlan>,
}
```

- 每个 `(agent_id, version)` 每节点最多一个 AgentActor；懒启动。
- Session 创建时拿 `Arc<ResolvedAgent>`；之后工具/模型直接调用，不经过 AgentActor。
- AgentActor 重启不影响已激活 Session；新 Session 重新解析。
- MCP 连接默认 per-session（隔离优先）；可选 `McpScope::Agent` 共享，需显式配置。
- 能力刷新发 `AgentCapabilitiesChanged`；active turn 用旧快照，新 turn 可切换。
- 健康状态：`Resolving → Ready → Degraded → Stopped`。

### 5.3 SessionActor

**负责**：会话的唯一逻辑写入点；队列、turn 生命周期、审批、订阅、恢复。  
**不负责**：模型调用、工具执行、磁盘 fsync、token 生成。

```text
SessionState {
  id, thread_id, agent_ref, environment,
  status: Creating|Active|Idle|Draining|Archived|Recovering|Failed,
  queue, active_turn,
  pending_approvals,
  subscribers,
  last_seq, last_committed_seq,
  home_node, lease
}
```

不变量：

- 一个 Session 同时最多一个 active Turn。
- 所有 durable 事件经 `SessionWriter`；`seq` 单调、无洞、可重放。
- actor handler 不 await 模型/工具/磁盘/网络；长任务交给 TurnWorker。
- 终态事件只写一次；turn epoch 递增后，迟到 worker 事件丢弃。
- 审批等待不占 actor：resolver + deadline，超时 deny。
- Session 重启由 Supervisor 显式恢复，不用 kameo 盲重启。

### 5.4 Turn

**负责**：一次输入到终态的有界执行。  
**不负责**：actor 身份、持久化细节、路由。

```text
Turn {
  id, parent_turn_id, trace_id,
  kind: BotRoute|AgentRun|Compact|Review|CodeMode,
  input, budget, epoch,
  state, profile,
  created_at
}
```

Turn 是状态机，不是循环。循环是 `TurnExecutor` 的一种实现。

### 5.5 BotActor

**负责**：每条消息的前台路由；记忆、目录、最近消息的重建；派发。  
**不负责**：持有 transcript、创建 Session、执行完整工具、长期上下文。

- 每个 conversation 一个 BotActor；mailbox 串行。
- 每条消息一个 `BotTurn`；最多 2 轮模型；无跨消息继承。
- 工具只有控制面：`sessions.list/get/send`、`bots.ask`、`memory.recall/write`、`reply`。
- 不能 spawn Session；只能向 Supervisor 发 `EnsureSession`。
- 路由决策结构化：`Reply | Dispatch | Ask | Ignore | EnsureSession`。
- 审计决策可持久化，但**不回灌**到下一条 Bot 上下文。
- 绑定 `conversation → session` 带 TTL；显式 Bot 意图可绕过绑定。

### 5.6 SupervisorActor

**负责**：目录、生命周期、放置、排空、节点成员、配额。  
**不负责**：模型、工具、token、对话历史。

- 目录：agents、sessions、bots、nodes、projects、bindings、tasks。
- 生命周期：注册 AgentSpec、EnsureSession、ArchiveSession、Drain、Shutdown。
- 放置：local/remote、sticky home、能力约束；v1 不自动迁移。
- 监督：AgentActor/NodeActor/MCP host 用 kameo supervision；Session 用显式恢复。
- 根保护：SupervisorActor 由 `RootGuard`/`openbot-supervisord` 拉起。
- 读请求走 store/read model，不全部打 actor mailbox。
- 目录持久化：`SessionRecord`/`AgentRegistry`/`BotRegistry`；启动重建。

### 5.7 NodeActor

**负责**：远端节点代理；连接、心跳、租约、命令转发、事件回传。  
**不负责**：远端业务状态、会话一致性决策。

- 每个 peer 一个 NodeActor；连接状态 `Connecting|Ready|Unreachable|Draining|Stopped`。
- 命令带 `command_id`，远端幂等；超时/取消显式。
- 事件用 `EventSinkActor` 批量回传；`from_seq` 回放；按 `seq` 去重。
- 分区 = `Unreachable`，不是 `Dead`；v1 不自动 failover。
- 远端注册名命名空间化：`session/{id}`、`agent/{id}/{version}`。
- 传输安全：peer allowlist、身份校验、加密；远程 spawn 需授权。

### 5.8 Gateway

**负责**：A2A/UI/CLI 的协议映射、鉴权、幂等、流式。  
**不负责**：业务状态、turn 状态机、持久化。

- 只依赖 `openbot-api` 的 service trait。
- 每个请求有 `request_id`；命令有 `command_id`；消息有 `client_msg_id`。
- 错误映射为稳定错误码 + 用户可读信息 + 下一步。
- 可水平扩展；无状态；订阅可重连。

---

## 6. 命令与消息

### 6.1 Supervisor

| 命令 | 语义 | 幂等 | 备注 |
|---|---|---|---|
| `RegisterAgent(AgentSpec)` | 校验并持久化新版本 | 是（content_hash） | 不改旧版本 |
| `EnsureSession(SessionSpec)` | 解析 Agent、放置、创建或返回现有 | 是（client key） | 不直接跑 turn |
| `ArchiveSession(id)` | 停止接收、flush、归档 | 是 | 保留日志 |
| `Drain(deadline)` | 停止新会话/新 turn，排空 | 是 | 自更新用 |
| `Place(session, node)` | 显式迁移/放置 | 是 | v1 仅排空后 |
| `List/Get` | 查询目录 | 只读 | 走 read model |
| `RegisterBot(BotSpec)` | 注册前台 | 是 | 不创建 conversation |

### 6.2 Agent

| 命令 | 语义 | 备注 |
|---|---|---|
| `Resolve(agent_ref)` | 返回 `Arc<ResolvedAgent>` | 懒解析、缓存 |
| `Refresh` | 重新加载工具/MCP/skills | 发能力变更事件 |
| `Health` | 返回可用性/降级原因 | 不阻塞 |

### 6.3 Session

| 命令 | 语义 | 备注 |
|---|---|---|
| `Enqueue(TurnInput, mode)` | 入队；返回 `Accepted` | `Queue/Steer/Interrupt` |
| `Cancel(turn_id, reason)` | 取消；epoch++ | 终态一次 |
| `ResolveApproval(id, decision)` | 审批；first wins | 超时 deny |
| `Subscribe(from_seq, sink)` | 订阅/回放 | 先 snapshot 后 live |
| `Query` | 状态/队列/用量 | 只读 |
| `Archive` | flush + 标记 | 可恢复 |
| `UpgradeAgent(version)` | 显式升级绑定 | 只影响新 turn |
| `WorkerEvent(turn_id, epoch, event)` | worker 回报 | 迟到丢弃 |

### 6.4 Bot

| 命令 | 语义 | 备注 |
|---|---|---|
| `Ingest(message)` | 新消息；立即 Accepted | 每条独立 |
| `Bind(conversation, session)` | 写路由绑定 | TTL |
| `Unbind` | 清除绑定 | 显式意图 |
| `Cancel` | 取消当前 BotTurn | 有界 |

### 6.5 Node

| 命令 | 语义 | 备注 |
|---|---|---|
| `SpawnSession(spec, command_id)` | 远端创建 | 幂等 |
| `StopSession(id, command_id)` | 远端停止 | 幂等 |
| `Subscribe(session, from_seq, sink)` | 远端订阅 | 批量 |
| `Heartbeat` | 租约续期 | 超时 Unreachable |
| `Drain(deadline)` | 远端排空 | 自更新 |

---

## 7. 关键流程

### 7.1 快路径

目标会话已确定：明确 `session_id`、sticky 绑定、A2A `contextId`、系统事件带 target。

```text
Gateway → SessionActor.Enqueue
        ← Accepted{client_msg_id, turn_id}      < 200ms
        ← Committed{seq}                        group commit
        ← TurnQueued / TurnStarted / ModelRequested
        ← ModelDelta（16–32ms 合并）
        ← ToolCall / ApprovalRequested / ToolOutput
        ← TurnCompleted
```

- `Accepted` 只表示入队；`Committed` 才是 durable。
- UI 用 `client_msg_id` 对账；未 Committed 显示“未确认”。
- 快路径省路由决策，不省鉴权、状态检查、队列策略、幂等。

### 7.2 Bot 路径

```text
用户消息 → BotActor.Ingest
  1. 立即 Accepted
  2. BotContextBuilder：最近消息 + memory + 目录快照 + 当前消息 + 绑定
  3. 模型有界路由（≤2 轮）→ BotDecision
  4. 校验目标/权限/状态
  5. Dispatch → SessionActor.Enqueue
  6. 回复“已交给 session X”并订阅
```

Bot 的上下文每次重建，不继承上一条 Bot 消息。

### 7.3 A2A

```text
Client → A2A Gateway → EnsureSession(contextId) → SessionActor.Enqueue
       ← Task(SUBMITTED/WORKING) → SSE TaskStatus/Artifact updates
```

- `contextId` = Thread/Session id；`taskId` = Turn id。
- 审批 → `INPUT_REQUIRED`；取消 → `CANCELED`。
- `messageId` 幂等；重复请求返回同一 task。
- `SubscribeToTask` 从 `from_seq` 回放 durable 事件。
- Bot 委派 Session：`parent_turn_id`，不把一个 task 横跨两个 actor。

### 7.4 审批

```text
ToolCall → risk check → ApprovalRequested event
        → UI/A2A/CLI 展示
        → ResolveApproval(id, decision)
        → 继续/拒绝工具 → ToolOutput
```

- `WaitingApproval` 不占 actor；resolver + deadline。
- 超时默认 deny；取消时丢 resolver；迟到 resolve 是 no-op。
- 审批文案必须包含：工具、参数摘要、风险、允许的决策、超时时间。

### 7.5 取消

- `Cancel` 设置 epoch++，取消 token，worker 尽快停。
- 迟到事件按 epoch 丢弃。
- 终态 `Cancelled { reason }` 只写一次。
- 已产生副作用的工具不自动回滚；在事件中标注副作用与幂等性。

### 7.6 恢复

```text
启动 → 加载目录 → 懒激活 Session
  → snapshot(seq=N) + replay tail
  → 重建 transcript / turn state
  → active turn → Interrupted
  → 不自动重放有副作用的工具
```

- Graceful shutdown：drain + flush。
- Crash：忽略尾部半条记录；以最后一个完整 `seq` 为准。
- Bot 不恢复上下文；下一条消息重建。
- Agent 懒解析；不可用时 Session 进入 Degraded，历史仍可读。

### 7.7 自更新

```text
openbot-supervisord
  → 通知 Supervisor Drain
  → 停止新 session/turn
  → active turn 给 deadline，超时取消
  → flush log，写 node_state
  → 退出
  → 替换 binary
  → 启动，replay，in-flight → Interrupted
  → Gateway 用 Last-Event-ID 重连
```

不是热加载。旧 session 与新 schema 不兼容时，跑完再升或显式迁移。

---

## 8. Turn 契约

### 8.1 Profile

| Profile | 上下文 | Executor | 预算 | 存储 | 输出 |
|---|---|---|---|---|---|
| `BotRoute` | memory + 最近消息 + 目录 | `ModelOnly` | ≤2 轮 | ephemeral | `BotDecision` |
| `AgentRun` | transcript + prompt + tools + skills | `ModelToolLoop` | 可配置 | durable | `TurnOutcome` |
| `Compact` | transcript 尾部 + 摘要指令 | `ModelOnly` | 1 轮 | durable | 摘要 |
| `Review` | diff + rubric | `ModelOnly` | 1 轮 | durable | review |
| `CodeMode` | 工具目录 + 脚本 | `Script` | 指令/时间预算 | durable | 工具结果 |

共享 `TurnRuntime`，不共享 actor 身份。

### 8.2 状态机

```text
Queued → Assembling → Sampling ─┬→ ExecutingTools → Sampling
                                ├→ WaitingApproval → ExecutingTools
                                └→ Finalizing → Completed
     └──────────────→ Cancelled / Failed / Interrupted
```

每个状态有：

- 进入条件；
- 允许的事件；
- deadline/预算；
- 取消语义；
- 终态迁移。

非法迁移由 `core` 纯函数拒绝；测试必须覆盖非法迁移。

### 8.3 TurnOutcome

```rust
Completed { stop: StopReason, usage }
Incomplete { reason: IncompleteReason, usage } // MaxSteps/MaxTokens/Timeout
Cancelled { reason: CancelReason, usage }
Interrupted { usage, usage_complete }
Failed { error: TurnError, usage }
```

- `MaxSteps` 是 `Incomplete`，不是 `Completed`。
- `Interrupted`（崩溃/关闭）与 `Cancelled`（用户/策略）分开。
- `TurnLoopError` 只表示宿主/不变量故障；预期终止都走 `TurnOutcome`。
- `TurnError { kind, message, retryable, provider_status, provider_code }`。

### 8.4 ModelStep

```rust
ModelStep {
    items: Vec<ModelItem>,      // 有序：Text / Reasoning / ToolCall
    stop_reason: StopReason,
    usage: TokenUsage,
    provider_state: Option<ProviderState>, // 原样回传的不透明块
}
```

- 保留顺序；不要用三个聚合字段做持久化。
- `reasoning_signature` 抽象为 `ProviderBlob`，兼容 Anthropic thinking、OpenAI reasoning item。
- `StopReason`：`EndTurn | ToolUse | MaxTokens | StopSequence | ContentFilter | Pause | Unknown`。
- 工具调用保留 `id/name/arguments/raw_arguments/provider_meta`。

### 8.5 TurnHost 写点

```text
prepare(step)        → 构造模型请求
on_step(step)        → 提交 assistant step
execute_tool(call)   → 执行工具
on_tool_result(...)  → 提交工具结果
on_stop(outcome)     → 提交终态，恰好一次
```

- 模型 provider 注入 loop，不藏在 host。
- 普通工具失败 `Ok(is_error=true)`；只有派发/宿主故障 `Err`。
- hooks（审批、审计、重试）独立于 host，默认 no-op。
- `on_stop` 可失败；落盘失败不能让 turn 假装完成。
- `SessionActor` 是逻辑写入者；`SessionWriter` 负责 seq/group commit；actor 不 await fsync。

### 8.6 上下文组装

顺序固定，稳定前缀优先，便于 prompt cache：

1. base instructions（模型族/模式）
2. tool definitions（稳定）
3. project instructions（AGENTS.md/项目配置）
4. skills index（只放元数据）
5. memory facts（有引用、有预算）
6. transcript（最近 + 摘要）
7. 当前输入

规则：

- token 预算 = context window - output reserve - tool schema reserve。
- 超预算先压缩旧 turn，再裁 memory，最后裁最近消息；不拆 tool call/result 对。
- 压缩是显式 `Compact` turn，产生 `CompactionCompleted` 事件。
- `ContextSnapshot { seq, token_count, prompt_hash }` 入事件；完整 prompt 只进 debug artifact。
- tokenizer 结果缓存；同一消息不重复 tokenize。
- memory recall 并行 + deadline；超时降级。

### 8.7 工具执行

- `ToolSpec` 对齐 codex：`Function | Namespace | Freeform | ToolSearch | WebSearch`。
- `Tool` 契约：name/spec/risk/execute/timeout/output cap/idempotency。
- 审批：`Never | OnRisk | Always | PerTool`；风险来自路径、命令、网络、写操作。
- 并行：独立工具可并行；审批串行；结果按 call index 排序。
- 失败：模型可见错误返回 `Ok(is_error=true)`；派发/宿主故障才 `Err`。
- 大输出：截断 + `truncated` + artifact 引用；模型看摘要，UI 可展开。
- 副作用工具不自动重试；需要幂等键的显式声明。
- 工具 panic 必须捕获并转为 `ToolPanicked`，不能带崩 worker。

### 8.8 重试与预算

| 项 | 默认 | 终止条件 |
|---|---|---|
| 模型请求 | 3 次，指数退避 + jitter | 达上限/取消/非重试错误 |
| 模型流 idle | 60s | 超时 → Incomplete/Failed |
| 工具调用 | 按工具配置 | deadline/取消 |
| 审批 | 5min | 超时 deny |
| turn 总时长 | 30min | 超时 → Incomplete |
| max steps | 50 | → Incomplete |
| max tool calls | 100 | → Incomplete |
| 队列深度 | 32 | 满 → `QueueFull`，UI 回滚 |

所有等待都必须能被取消；所有重试都必须有上限。

### 8.9 父子 Turn

- Bot 委派 Session：`parent_turn_id` 关联。
- 父 turn 两种策略：
  - `Dispatched`：立即完成，返回子 turn handle；
  - `WaitChild`：有界等待子 turn，再汇总。
- 不把一个 A2A task 横跨两个 actor；用 `trace_id` + `parent_turn_id` 关联。
- 子 turn 失败不自动重试父 turn；父 turn 决定降级/重派。

---

## 9. 事件、日志与一致性

### 9.1 Durable vs Ephemeral

| 类型 | 示例 | 落盘 | seq | 用途 |
|---|---|---|---|---|
| Durable | UserInput、TurnStarted、AssistantStep、ToolCall、Approval、ToolResult、TurnCompleted、Compaction | 是 | 是 | 回放、A2A、审计、恢复 |
| Ephemeral | TextDelta、ReasoningDelta、ToolProgress | 否 | 否 | 实时 UI/SSE |
| Debug | raw provider JSON、完整 prompt | 可选 artifact | 否 | 排障，默认折叠 |

Token delta 不进 actor mailbox：Worker → broadcast；durable 事件走 SessionWriter。

### 9.2 单写入点与序号

```text
SessionActor（逻辑写入者）
   → SessionWriter（独占 log/seq）
       → append(seq)
       → group commit / fsync
       → publish durable event
```

- `seq` 每 session 单调递增，无洞；`(session_id, seq)` 唯一。
- `(session_id, seq)` 是 SSE `id`、A2A 事件 id、远端去重键。
- 终态只写一次；turn epoch 围栏。
- 时间戳只用于展示；排序用 `seq`。

### 9.3 Accepted / Committed

| 模式 | Accepted | 启动 turn | 崩溃风险 |
|---|---|---|---|
| `Strict` | commit 后 | commit 后 | 不丢 |
| `Balanced`（默认） | 入队后 | commit 后 | 未 commit 丢失，UI 显示未确认 |
| `Fast` | 入队后 | 立即 | 可能丢；仅非关键场景 |

- 终态永远 `Strict`。
- UI 以 `client_msg_id` 对账；未 Committed 不显示“已发送”。

### 9.4 日志、快照、投影

- `SessionLog`：append-only、分段、CRC、`seq`、`kind`、`payload`。
- `Snapshot`：每 N 事件或 M 字节；`snapshot-{seq}`；启动时 snapshot + tail。
- `ThreadStore`：用户可见消息投影；异步、幂等、按 `seq` 更新。
- 投影失败不影响 turn；投影滞后暴露 `projection_lag`。
- 日志损坏：从最后一个完整记录恢复；尾部半条丢弃并告警。

### 9.5 并发矩阵

| 重叠操作 | 允许中间态 | 处理 |
|---|---|---|
| 新消息 vs Sampling | `TurnQueued` | 默认 queue；steer 只在安全点；interrupt 先取消 |
| Cancel vs Sampling | `Cancelled` | epoch++；迟到丢弃 |
| Cancel vs WaitingApproval | `Cancelled` | 丢 resolver；迟到 no-op |
| 审批超时 vs resolve | 先到者赢 | oneshot + deadline |
| worker panic vs cancel | 先到终态赢 | 只允许一个 terminal |
| Session 重启 vs active turn | `Interrupted` | replay；不自动重放副作用 |
| AgentSpec 更新 vs active session | 旧版本继续 | 显式 upgrade |
| 远端重复命令 | 幂等 | `command_id` 去重 |
| MCP 断开 vs tool call | `ToolUnavailable` | 重试预算/降级 |
| 慢订阅者 | lagged | 合并/丢弃 delta；断开 + `from_seq` 回放 |

### 9.6 事件 schema 与版本

```text
EventEnvelope {
  v: u16,
  session_id, seq,
  turn_id?, parent_turn_id?,
  trace_id,
  ts,
  kind,
  payload
}
```

- `v` 是事件 schema 版本；replay 用 upcaster。
- 不允许改变已有字段语义；只加字段或新版本。
- AgentSpec/prompt/tool schema 都有 `content_hash`，进事件。
- 旧日志在新 binary 上必须能 replay；不能则阻止升级或显式迁移。

---

## 10. 存储

### 10.1 接口

| 接口 | 职责 | 默认实现 |
|---|---|---|
| `SessionLog` | append/replay/snapshot | 每 session 分段 append 文件 + group commit |
| `ThreadStore` | 用户可见消息投影 | SQLite（WAL） |
| `SessionRecordStore` | 目录索引 | SQLite |
| `AgentRegistry` | AgentSpec 版本 | SQLite + 文件资产 |
| `BotRegistry` | BotSpec | SQLite |
| `RoutingStore` | conversation→session 绑定 | SQLite |
| `TaskStore` | A2A task/幂等 | SQLite |
| `MemoryStore` | 长期事实/召回 | SQLite + 可选向量索引 |
| `ArtifactStore` | 大输出/文件 | 本地内容寻址目录/S3 |
| `SecretStore` | 密钥引用 | env/keyring |

热日志不压缩，保证 append 和顺序 scan；轮转后的冷段可压缩；snapshot 用 zstd。

### 10.2 一致性

- 日志是唯一真相源；投影可重建；目录可重建。
- 禁止双写：SessionActor 不直接写 ThreadStore；投影器消费日志。
- 投影更新幂等：`INSERT OR REPLACE ... WHERE seq <= ?`，按 `seq` 防回退。
- 跨 store 不做分布式事务；用 outbox/事件驱动。

### 10.3 保留与导出

- 归档 session 保留日志；可配置 TTL。
- 导出：`session.jsonl.zst` + manifest（版本、hash）。
- 删除：先标记，再异步 GC；artifact 引用计数。
- 备份：目录 + 日志 + artifact；恢复后 replay。

---

## 11. 安全

### 11.1 信任边界

| 边界 | 风险 | 控制 |
|---|---|---|
| 用户输入 → Agent | prompt injection | 工具审批、最小权限、sandbox |
| 模型输出 → 工具 | 任意命令/路径 | 参数校验、风险分级、审批 |
| 工具 → 系统 | 文件/网络/进程 | sandbox、白名单、资源限制 |
| MCP server → 工具 | 不可信工具 | 服务器信任级别、工具 allowlist |
| A2A peer → Agent | 未授权任务 | Agent Card auth、任务级授权、限流 |
| 远程节点 → 本地 | 未授权 spawn/读取 | peer allowlist、身份、加密 |
| Boa 脚本 → 宿主 | 死循环/越权 | 指令预算、无 ambient IO、subprocess 降级 |

### 11.2 沙箱

- 模式：`ReadOnly | WorkspaceWrite | DangerFullAccess`（对齐 codex 语义）。
- 约束：cwd、路径 allowlist、env scrub、网络策略、进程数/CPU/内存/时间。
- Shell 工具：可执行 allowlist；命令解析用于风险分级，不作为唯一安全边界。
- 写操作：workspace 外默认拒绝；需要审批或显式权限。
- 跨平台：macOS seatbelt、Linux landlock/namespace、Windows job object（后续）。

### 11.3 审批

- 策略：`Never | OnRisk | Always | PerTool`。
- 风险输入：命令、路径、网络、写、删除、密钥、MCP 工具。
- 超时 deny；取消时无 resolver；审批审计不可篡改。
- UI 必须展示参数摘要和风险；不能只显示“允许/拒绝”。

### 11.4 密钥与数据

- provider/MCP/A2A 密钥只在 SecretStore；AgentSpec 只存 ref。
- 日志/事件/错误默认 redaction；密钥/token 不落盘。
- Prompt/raw provider JSON 可能含敏感数据：debug artifact 需权限和 TTL。
- 删除/导出按 tenant/session 维度。

### 11.5 多租户

- `tenant_id` 进入 session/memory/artifact/审计。
- 目录查询强制 tenant 过滤；跨租户引用拒绝。
- 配额：并发 session、turn、token、工具调用、存储。
- 远程节点按 tenant 授权；禁止跨租户放置。

---

## 12. 性能

### 12.1 “顶尖”的定义

端到端延迟由 provider 主导；OpenBot 的目标是**框架额外开销**进入个位数毫秒到几十毫秒，并且可回归。

| 指标 | 初始目标 |
|---|---|
| `Accepted` p99（内存） | ≤ 20ms |
| `Accepted` p99（durable） | ≤ 200ms |
| 首状态事件 p99 | ≤ 10ms |
| TTFT 额外开销 p99 | ≤ 30ms（不含 provider/网络） |
| token 合并 | 16–32ms/批 |
| durable append p99 | ≤ 5ms（group commit） |
| 终态 fsync p99 | ≤ 20ms |
| Session 激活 p99 | ≤ 100ms @10k events |
| 工具调度额外开销 p99 | ≤ 10ms |
| 远程事件 p99 | ≤ 100ms（批量） |
| 在线 session / 并发 sampling | 1k / 100（单节点初始目标） |
| 空闲 session 内存 | ≤ 1MB |
| 启动目录加载 | ≤ 1s @10k sessions |

这些是初始目标，必须用基准校准；不达标不放行里程碑。

### 12.2 热路径规则

1. 控制面/数据面分离；actor 只做状态迁移。
2. actor handler 不 await 模型/工具/磁盘/网络。
3. `SessionWriter` 独占 log/seq；group commit；不每条 fsync。
4. token delta 不落盘、不过网、不进 actor mailbox；Worker → broadcast。
5. durable 事件批量提交；终态严格 fsync。
6. 有界队列；命令满返回 `Busy`；delta 满合并/丢弃；终态不丢。
7. 慢订阅者断开 + `from_seq` 回放，不拖慢 turn。
8. 零拷贝：`Arc<str>`/`Bytes`/`Arc<ResolvedAgent>`；不 clone 全量 transcript。
9. 增量 token 计数；稳定前缀；prompt cache；memory recall 并行 + deadline。
10. HTTP 复用：共享 `reqwest::Client`、HTTP/2、TLS 预热、连接池、zstd（支持时）、重试 jitter。
11. 独立工具并行；审批串行；输出 cap + artifact。
12. 远程批量 + 压缩；不逐 token 过网。
13. Boa 专用线程；离开热路径；高频 code mode 走 subprocess/可替换 runtime。
14. 启动懒加载；snapshot + tail；不扫全量日志。

### 12.3 尾延迟来源

| 来源 | 表现 | 缓解 |
|---|---|---|
| provider 排队/限流 | TTFT 长 | 多 provider、重试 jitter、配额、降级模型 |
| 磁盘 fsync | 提交慢 | group commit、NVMe、分段、异步 flush |
| actor mailbox 堆积 | 命令延迟 | 控制/数据分离、读走 store、批处理 |
| 慢订阅者 | 广播阻塞 | 每订阅者有界队列、丢弃 delta、断开回放 |
| 大工具输出 | 序列化/传输慢 | 截断、artifact、摘要 |
| 全量 tokenize | CPU 尖峰 | 增量计数、缓存、后台预热 |
| MCP 慢工具 | turn 卡住 | 超时、并行、熔断 |
| 远程网络 | 事件延迟 | 批量、压缩、QUIC/TCP 调优 |
| Boa 脚本 | CPU/死循环 | 预算、专用线程、subprocess |

### 12.4 基准与门禁

- 微基准：turn 状态机、append/seq、context 组装、tokenizer、序列化、广播。
- 负载：mock provider 控制 TTFT；1k 在线 session / 100 并发 sampling；p50/p95/p99。
- 混沌：慢盘、慢 provider、取消/审批竞争、慢订阅者、远程断连。
- 回归：p99 退化 >10% 或内存 >20% 失败；release + LTO；不用 debug 数据。
- 工具：criterion、火焰图、tokio-console、kameo-console。

---

## 13. 协议

### 13.1 模型 API（出站）

复用 grok-build：

```text
vendor/grok-build/
  xai-grok-sampler/        # SamplingClient + stream_*
  xai-grok-sampling-types/
  xai-grok-auth/           # 薄依赖，必要时 patch
  xai-grok-version/
```

- 三个后端：`stream_chat_completions`、`stream_responses`、`stream_messages`。
- `SamplerConfig` 已支持 `api_key`、`base_url`、`api_backend`、`auth_scheme`（Bearer/XApiKey）、`extra_headers`、`request_compression`、`force_http1`、`idle_timeout`。
- `SamplingClient` 可 Clone，共享 reqwest 连接池。
- `stream_messages` 保留 block 顺序和 thinking signature；`stream_responses` 处理 reasoning/output_index。
- 用 Layer 1/2，不用 `SamplerActor`；重试/取消/事件由 TurnWorker 控制。
- `openbot-model-grok` 做防腐层：`ModelRequest/ModelEvent` ↔ sampler 类型；不把 xAI 类型泄漏到 core。
- vendor 锁 commit；Apache-2.0 NOTICE；只读 mirror，不依赖 main。

### 13.2 A2A（入/出）

- v1.0；先 JSON-RPC + SSE，gRPC binding 后置。
- Agent Card：name/description/skills/capabilities/security/supportedInterfaces。
- 方法：`SendMessage`、`SendStreamingMessage`、`GetTask`、`CancelTask`、`SubscribeToTask`。
- `contextId` = Thread；`taskId` = Turn；`messageId` 幂等。
- 状态映射：

| 内部 | A2A |
|---|---|
| `WaitingApproval` | `INPUT_REQUIRED` |
| `Completed` | `COMPLETED` |
| `Incomplete` | `FAILED`（或 `COMPLETED` + truncated，显式约定） |
| `Cancelled` | `CANCELED` |
| `Interrupted` | `FAILED`（retryable） |
| 策略拒绝 | `REJECTED` |

- 流式：durable 事件 → TaskStatus/Artifact；不逐 token。
- 鉴权：Agent Card security scheme；任务级授权；限流。
- 暴露对象：v1 推荐 AgentSpec；Bot 作为 A2A 前门需要父子 turn 协调，后置。

### 13.3 UI

- 传输：SSE 下行 + HTTP/WS 上行；`id = seq`；`Last-Event-ID` 重连。
- 命令：send/cancel/approve/retry/switch；带 `client_msg_id`/`command_id`。
- 乐观 UI：用户消息立即显示“发送中”；Committed → 已发送；QueueFull/Denied → 回滚。
- 渐进披露：默认摘要 + 状态 + 下一步；tool trace/reasoning/raw 折叠。
- 性能：16–32ms 批量更新；虚拟列表；不逐 token 重渲染。
- 安全：鉴权、CSRF、XSS 清洗、artifact 权限。

### 13.4 Actor 传输

- kameo remote/libp2p；仅内部。
- 注册名命名空间化；DHT lookup 只作发现，目录以 Supervisor 为准。
- 命令/事件分本地类型与远端 wire 类型；不直接远程序列化内部句柄。
- 远端事件批量、压缩、`from_seq` 回放、按 `seq` 去重。
- 不把 token 流走远程 actor；本地 coalesce 后只发 durable/摘要。

---

## 14. codex-rs 对齐

| codex-rs | OpenBot |
|---|---|
| `tools::ToolSpec`（Function/Namespace/Freeform/ToolSearch/WebSearch） | `openbot-tools` 同构 |
| `apply-patch` Freeform + Lark grammar + JSON fallback | `openbot-tools::apply_patch` |
| `prompts`（model_instructions/update_plan/permissions/compact/review/multi_agent/guardian） | `openbot-prompts` 组合式 |
| `code-mode` + `v8-poc` | `openbot-js` boa，接口对齐 |
| `rmcp-client` | `openbot-mcp` |
| `skills` | `openbot-skills` |
| `protocol/app-server` | 不作为 v1 依赖；未来可加 adapter |
| `rollout/trace` | durable event log |

规则：

- 工具 schema、apply_patch 语法、提示词文本逐字对齐时保留 Apache-2.0 归属。
- 提示词和 schema 用 golden test 锁版本；升级必须显式 diff。
- 模型族差异：OpenAI freeform 工具在 Anthropic 上降级为 JSON function schema。
- 不复制 codex 的内部架构；只对齐对外契约。

---

## 15. 上下文规则

| 上下文 | 构建者 | 数据来源 | 持久化 | 是否跨消息累积 |
|---|---|---|---|---|
| Session 上下文 | `SessionContextBuilder` | SessionLog/ThreadStore + AgentSpec + memory + skills | 是 | 是 |
| Bot 上下文 | `BotContextBuilder` | 最近消息 + memory + 目录 + 当前消息 | 否 | 否 |
| Agent 资产 | AgentActor | AgentSpec/文件资产 | 是 | 不适用 |
| 压缩摘要 | `Compact` turn | transcript 尾部 | 是 | 作为消息 |
| Code mode | Turn profile | 工具目录 + 脚本 | 事件 | 单 turn |

规则：

- Session 不向 Bot 要上下文；Bot 不向 Session 要内部状态。
- Bot 只读用户可见消息/摘要，不读 reasoning/tool trace。
- Memory 带 provenance；写入有 scope；不复制 transcript。
- 跨 session 不共享对话上下文；需要共享时走 MemoryStore/Agent 级 memory scope。

---

## 16. 扩展点

| 想加什么 | 改哪里 | 不需要改 |
|---|---|---|
| 新工具 | `openbot-tools` 实现 `Tool` + 注册 | actors |
| 新模型协议 | `openbot-model-*` 实现 `ModelProvider` | core/actors |
| 新存储 | 实现 `SessionLog/ThreadStore/...` | actors |
| 新内存后端 | 实现 `MemoryStore` | actors |
| 新协议 | 实现 `openbot-api` 的 service trait + gateway | actors |
| 新 JS runtime | 实现 `ScriptRuntime` | turn/core |
| 新节点传输 | 实现 `NodeTransport` | session |
| 新事件 | 加 `EventKind` + upcaster + golden test | 旧 replay |
| 新提示词 profile | `openbot-prompts` 加 section + golden | actors |
| 新 UI 视图 | 消费事件投影 | 后端 |

扩展的验收：新 adapter 有契约测试；不改变已有事件语义；不引入跨层依赖。

---

## 17. 代码结构

```text
crates/
  openbot-core       纯数据 + turn 状态机：ids/spec/event/outcome/error
  openbot-api        service trait + DTO（端口）
  openbot-prompts    提示词资产 + 组合 + golden tests
  openbot-tools      ToolSpec/registry/builtins/approvals/apply_patch
  openbot-model      ModelProvider + ModelEvent + tokenizer trait
  openbot-model-grok vendor sampler 适配层
  openbot-store      SessionLog/ThreadStore/SessionRecord/Artifact
  openbot-actors     supervisor/agent/session/bot/node
  openbot-runtime    sandbox/exec/file ops
  openbot-mcp        MCP host/client/catalog
  openbot-skills     SKILL.md index/progressive loading
  openbot-memory     memory store/recall
  openbot-a2a        Agent Card + JSON-RPC + SSE
  openbot-gateway    UI SSE/WS + admin
  openbot-js         boa script host（code mode）
  openbot-server     composition root + binaries
  openbot-supervisord 外部进程监督/自更新（bin）
  openbot-testkit    fake model/tools/clock + harness
```

依赖：

```text
core ← api ← actors ← server
core ← capabilities ← actors
model ← model-grok
store ← actors
a2a/gateway ← api
```

`SessionActor` 拆分：

```text
session/
  actor.rs       命令处理/状态迁移
  writer.rs      seq/group commit/广播
  state.rs       内存状态
  worker.rs      模型/工具循环
  context.rs     上下文组装
  approvals.rs   resolver/deadline
  recovery.rs    replay/snapshot
```

文件规范：

- 模块头 3–6 行：负责什么、不负责什么。
- 一个文件只讲一件事；入口在顶部。
- Rust 模块 ≤500 行，超过拆；handler 不 await 外部 IO。
- 测试与实现同文件（`#[cfg(test)]`）或独立 integration；E2E 放 `tests/`/`scripts/e2e`。
- `panic = unwind`：actor/tool 隔离依赖 unwind；不要全局 `panic=abort`。
- Tokio multi-thread；Boa 专用线程；可选 mimalloc/jemalloc，先基准再选。

---

## 18. 配置与部署

### 18.1 配置

- `openbot.toml`：server、storage、providers、agents、bots、security、limits、telemetry。
- `agents/*.toml`：AgentSpec；`bots/*.toml`：BotSpec。
- `skills/*/SKILL.md`；`prompts/`；项目 `AGENTS.md`。
- 密钥：env/keyring，配置只存 ref。
- 配置校验失败 fail fast；未知字段告警，不静默忽略。

### 18.2 目录

```text
data/
  sessions/{session_id}/log-*.jsonl
  sessions/{session_id}/snapshot-*.json.zst
  artifacts/{sha256}
  openbot.db              # directory/thread/task/memory index
  secrets/                # 只存权限受控的 ref
```

### 18.3 部署

- 单进程：`openbot server --config openbot.toml`。
- 控制面/worker：`--role control|worker`；NodeActor 连接。
- 自更新：`openbot-supervisord` 管理 binary；drain 协议；health/ready。
- TLS：A2A/UI 终止在 gateway 或 reverse proxy。
- 端口：UI/API、A2A、admin、metrics；默认绑定 localhost。

---

## 19. 可观测性与运维

### 19.1 指标

- 延迟：Accepted、Committed、TTFT、turn duration、tool latency、A2A task latency。
- 吞吐：turns/s、tokens/s、events/s、tool calls/s。
- 队列：mailbox depth、turn queue depth、subscriber lag、remote backlog。
- 存储：append p99、fsync p99、log size、snapshot time、projection lag。
- 错误：provider error rate、tool error rate、MCP reconnects、remote unreachable。
- 资源：CPU、RSS、线程数、fd、Boa script CPU。
- 业务：session active/idle、approval pending、queue full、quota rejects。

### 19.2 追踪

- `trace_id` 贯穿 Gateway→Bot→Session→Worker→Model/Tool→A2A。
- span：`session.activate`、`turn.run`、`model.stream`、`tool.call`、`approval.wait`、`log.append`。
- 日志结构化；密钥 redaction；raw provider 只在 debug artifact。

### 19.3 运维

- `/healthz`、`/readyz`（drain 时 not ready）。
- drain：停止新 turn；active turn deadline；flush；退出。
- 恢复：replay；in-flight → Interrupted；告警。
- 备份/恢复：日志 + snapshot + artifacts + db。
- 配额/限流：tenant/session/turn/tool。
- Runbook：慢盘、provider 故障、MCP 断连、远程分区、日志损坏。

---

## 20. 测试策略

| 层 | 测什么 | 必须能失败的用例 |
|---|---|---|
| 单元 | turn 状态机、seq、事件 schema | 非法迁移、双终态、seq 回退 |
| 属性 | 单调 seq、replay 等价、幂等 | 重复命令、重复 messageId、乱序事件 |
| 集成 | Supervisor/Session/Bot/Gateway | 取消/审批竞争、队列满、重连 |
| 契约 | Tool/Model/Memory/Protocol adapter | schema 不兼容、错误映射 |
| 混沌 | 慢盘、provider 超时、MCP 断、远程分区 | 终态丢失、订阅者拖垮 turn |
| 性能 | 微基准/负载/尾延迟 | p99 退化、内存增长 |
| 安全 | sandbox、审批、redaction、authz | 路径逃逸、密钥泄漏、跨租户 |
| Golden | prompt/tool schema/事件 | 文本/schema 漂移 |

规则：每个不变量先构造失败场景；没红过的测试不算数。CI 门禁：p99 退化 >10%、内存 >20% 失败。

---

## 21. 里程碑

| 阶段 | 交付 | 退出条件 |
|---|---|---|
| M0 | core（ids/spec/event/turn）+ testkit fake model | 非法迁移/seq/replay 测试全红过；性能微基准基线 |
| M1 | Supervisor + Agent + Session + Writer + Worker + SSE + 最小 UI | 单 session 端到端；取消/审批/重连；SLO 达标 |
| M2 | Bot + memory + 路由绑定 + 派发 | Bot 重启不丢上下文；2 轮上限；快路径/回退 |
| M3 | A2A server + Agent Card + TaskStore | task↔turn、INPUT_REQUIRED、幂等、断线回放 |
| M4 | 恢复 + drain + supervisord + schema 版本 | kill -9 恢复；升级后补事件；旧日志 replay |
| M5 | kameo remote + NodeActor + EventSink | 远端订阅不丢终态；分区 Unreachable；重复命令幂等 |
| M6 | MCP + skills + boa code mode + 完整 UI | 降级/预算终止可测；安全测试通过 |

不跳阶段：M4 之前不做 M5；单机数据面不稳定不做分布式。

---

## 22. 已知限制与风险

| 风险 | 影响 | 缓解 |
|---|---|---|
| Boa 性能/无抢占 | code mode 慢/死循环 | 专用线程、指令预算、subprocess、可替换 runtime |
| kameo remote 成熟度 | 远端延迟/重名 | 命名空间、批处理、目录为准、契约测试 |
| grok-build 只读 mirror | vendor 漂移 | 锁 commit、NOTICE、薄适配层、契约测试 |
| provider 差异 | freeform/reasoning 不兼容 | 能力表、降级 schema、provider_state |
| 自更新 schema 不兼容 | 旧 session 无法恢复 | 版本门禁、跑完再升、显式迁移 |
| 多租户安全 | 越权/泄漏 | tenant 过滤、sandbox、审批、审计 |
| 尾延迟 | 用户体验 | 控制/数据分离、group commit、背压、基准门禁 |
| A2A 版本演进 | 协议不兼容 | v1.0 锁定、版本头、兼容测试 |
| 提示词/工具漂移 | 行为回归 | golden test、content hash、显式升级 |
| 无自动 failover | 节点故障中断 | v1 接受；后续 lease/共识 |

---

## 23. 关键决策

| # | 决策 | 理由 | 备选 |
|---|---|---|---|
| D1 | AgentSpec 与 AgentActor 分离 | 定义不可变、可版本化；宿主可重启 | 一个 AgentActor 既定义又运行 |
| D2 | Session 拥有日志，Bot/Agent 只引用 | 避免级联故障；支持远程/迁移 | Bot/Agent 拥有 Session |
| D3 | Turn 是有界契约，不是循环 | Bot/Session/Compact 共用 runtime | 一个通用 agent loop |
| D4 | AgentActor 返回 `Arc<ResolvedAgent>` | 避免每工具一跳；重启不影响会话 | 每次工具调用走 AgentActor |
| D5 | 单写入点 + group commit | 线性一致 + 吞吐 | 多写 + 冲突解决 |
| D6 | Durable/Ephemeral 分离 | 日志不膨胀；实时流不落盘 | 所有 token 落盘 |
| D7 | A2A 只做边界 | 内部 typed actor 更快 | A2A 做内部总线 |
| D8 | 模型协议 vendor grok-build | 不重复写三套 HTTP/SSE；已验证可复用 | 自写 adapter |
| D9 | Boa 只做 code mode/插件 | Rust 原生；避免多 runtime | V8/QuickJS |
| D10 | 本地优先，远程后置 | 先稳定单机数据面 | 一开始分布式 |
| D11 | 自更新 = drain+restart+replay | Rust 无稳定热加载 | 热补丁/动态库 |
| D12 | v1 不做自动 failover | 避免假共识/脑裂 | lease + 共识 |

---

## 24. 开放问题

这些不阻塞 M0/M1，但需要在对应阶段拍板：

1. **默认存储**：per-session 分段文件 vs 单 WAL（SQLite/redb）？先用接口 + 基准决定。
2. **A2A gRPC binding**：M3 只做 JSON-RPC/SSE，gRPC 是否 M5 后？
3. **多租户**：v1 是否只做单租户 + 预留字段？
4. **Code mode 信任级别**：模型生成脚本默认 in-process 还是 subprocess？
5. **Agent 升级 UX**：active session 是否允许显式升级，还是只能新 Session？
6. **远程放置**：v1 只支持显式 placement，还是自动选择？
7. **UI 技术栈**：只定事件契约，前端框架后定。
8. **Prompt 对齐粒度**：逐字复制 codex 提示词，还是按模型族重写？

---

## 25. 附录

### A. Turn 状态迁移

| From | Event | To | Guard |
|---|---|---|---|
| Queued | Start | Assembling | 有预算/未取消 |
| Assembling | ContextReady | Sampling | 上下文构建成功 |
| Assembling | Fail | Failed | 上下文/预算错误 |
| Sampling | Step | ExecutingTools | 有 tool calls |
| Sampling | Final | Finalizing | 无 tool calls |
| Sampling | Approval | WaitingApproval | 工具需审批 |
| WaitingApproval | Approved | ExecutingTools | 未超时/未取消 |
| WaitingApproval | Denied | Sampling | 工具结果=拒绝 |
| WaitingApproval | Timeout | Sampling | 默认 deny |
| ExecutingTools | ToolResult | Sampling | 结果已提交 |
| Finalizing | Commit | Completed | 终态落盘 |
| Any | Cancel | Cancelled | epoch++ |
| Any | Crash | Interrupted | 恢复时 |
| Any | Error | Failed | 不可重试 |

### B. 事件目录

- Session：`SessionCreated`、`AgentBound`、`SessionArchived`、`SessionRecovered`。
- Turn：`TurnQueued`、`TurnStarted`、`AssistantStep`、`TurnCompleted/Incomplete/Cancelled/Interrupted/Failed`。
- Tool：`ToolCallRequested`、`ApprovalRequested`、`ApprovalResolved`、`ToolResult`、`ToolPanicked`。
- Context：`ContextAssembled`、`CompactionStarted/Completed`。
- Agent：`AgentCapabilitiesChanged`、`AgentDegraded`。
- Remote：`NodeUnreachable`、`NodeRecovered`。

### C. 错误分类

```text
TurnErrorKind = Model | Tool | Policy | Context | Budget | Internal
ToolErrorKind = InvalidArgs | Denied | Timeout | Unavailable | Panic | ExitNonZero | Truncated
TurnLoopError = Host | Invariant | Log | Config
```

### D. A2A 映射

见 13.2；补充：

- `AUTH_REQUIRED`：provider/MCP 需要用户授权时。
- `REJECTED`：策略拒绝（非模型失败）。
- `artifacts`：最终消息、文件、diff；大内容走 ArtifactStore。

### E. 配置示例

```toml
[server]
bind = "127.0.0.1:8787"
data_dir = "./data"
role = "standalone"

[[providers]]
id = "openai"
base_url = "https://api.openai.com/v1"
api_backend = "responses"
api_key_env = "OPENAI_API_KEY"

[[providers]]
id = "anthropic"
base_url = "https://api.anthropic.com/v1"
api_backend = "messages"
api_key_env = "ANTHROPIC_API_KEY"
extra_headers = { "anthropic-version" = "2023-06-01" }

[agents.coder]
model = "openai/gpt-5.1-codex"
prompt = "codex"
tools = ["shell", "apply_patch", "update_plan", "view_image"]
sandbox = "workspace-write"
approval = "on-risk"

[limits]
max_steps = 50
max_tool_calls = 100
turn_timeout_secs = 1800
```

### F. 最小可运行切片

M0/M1 只做：

1. `core` 的 Turn/Event/Outcome；
2. `SessionActor + SessionWriter + TurnWorker`；
3. `openbot-model-grok` 的 Responses 后端；
4. `shell` + `apply_patch`；
5. SSE + 最小 UI；
6. 取消/审批/重连/恢复测试。

Bot、A2A、MCP、skills、code mode、远程 actor 都在之后。

---

**一句话总结：Agent 是定义，Session 是执行，Bot 是前台，Supervisor 是目录；Turn 是有界契约；日志是唯一真相；token 不碰磁盘、网络和 actor mailbox。**
