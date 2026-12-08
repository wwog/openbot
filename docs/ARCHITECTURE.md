# OpenBot 架构设计

> 版本：v0.1（目标架构）
> 状态：最终预期；实现路线见 [roadmap.md](./roadmap.md)，Bot 详细设计见 [BOT.md](./BOT.md)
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
21. 已知限制与风险
22. 关键决策
23. 附录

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
- v1 不做 Zed ACP 编辑器协议。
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
| `Session` | 持久会话身份 + 执行绑定：环境、Agent 版本、队列、审批、日志 |
| `Transcript` | 用户可见消息的读模型；由 `SessionLog` 投影，不是第二套会话身份 |
| `SessionActor` | Session 的 actor；逻辑单写入点；不执行模型/工具 |
| `SessionWriter` | SessionActor 独占的落盘 task：分配 `seq`、group commit、广播 durable 事件 |
| `Turn` | 一次输入到终态的有界执行；不是 actor |
| `TurnProfile` | Turn 的模板：ContextBuilder、Executor、Policy、Store |
| `TurnHost` | Turn 的写入点与回调接口；由 SessionActor 实现；BotTurn 使用独立 host |
| `BotProfile` | 不可变、版本化的 Bot 定义：soul、发现卡、level、visibility、scope、Agent 引用、SessionTemplate、记忆策略、预算 |
| `BotThread` | Bot 的认知/社交对话身份；不是 Session；有独立事件日志与 seq |
| `BotTurn` | 一条 Bot 消息到终态的有界只读认知 turn；独立于 Session `Turn` |
| `BotMessage` | BotThread 中的消息 + turn envelope（intent/parent/hop/budget） |
| `DiscoveryCard` | 从 soul 生成的 ≤200 字公开描述 + 结构化标签；跨 Bot 只传卡 |
| `SessionTemplate` | Bot 拉起 Session 时使用的执行模板：Agent、插件/skills、sandbox、审批、workspace |
| `BotActor` | 每 `(bot_id, thread_id)` 一个；只读认知 turn；不拥有 Session 生命周期 |
| `BotThreadWriter` | 每个 BotThread 独占的 append/seq 写入点（实现为 `BotThreadLog`）；参与者 BotActor 共享 |
| `SupervisorActor` | 目录 + 生命周期 + 放置 + 排空 |
| `NodeActor` | 远端节点代理：连接、心跳、租约、命令转发、事件回传 |
| `Gateway` | A2A/UI/CLI 协议边缘；无业务状态 |
| `Event` | 会话状态变更；分 durable 与 ephemeral |
| `Approval` | 一次待决审批；resolver + deadline |
| `Artifact` | 大输出/文件；内容寻址存储，事件只存引用 |
| `Memory` | 长期事实；带 scope、provenance、时间 |
| `Skill` | `SKILL.md`：元数据进 prompt，正文按需加载 |
| `MCP` | Model Context Protocol server；工具目录 + 连接 |

**Session 是唯一执行身份，BotThread 是认知/社交身份**：两者不复用 id 空间、不共享 transcript 或 turn 状态机。A2A 的 `contextId` 仍直接用 `session_id`。BotThread 用于 Bot 与人/其他 Bot 的对话，不引入第二个执行身份；不要把它叫成 Session 或复用 Session 的状态机。Bot 的详细协议见 [BOT.md](./BOT.md)。

### 3.2 所有权

| 资源 | 所有者 | 引用者 | 可写性 |
|---|---|---|---|
| Agent 定义 | AgentRegistry | AgentActor / Session | 新版本追加，不改旧版本 |
| Bot Profile | Bot 自己 | BotActor / BotDirectory | BotRegistry 新版本追加，不改旧版本 |
| BotThread 事件 | BotThreadWriter（每 thread 独占） | BotActor/Gateway/UI | 单写、seq 单调 |
| Bot 上下文 | 无 | — | 每个 BotTurn 采样重建 |
| Session 目录/owner | SupervisorActor + SessionRecordStore | Gateway/Bot | Supervisor 写 |
| 会话历史、事件日志 | SessionActor + SessionWriter | Gateway/A2A/远端订阅 | 单写 |
| Transcript 读模型 | TranscriptStore | Bot/UI/A2A 查询 | 只读投影 |
| 目录、放置 | SupervisorActor | Gateway/Bot/Agent | Supervisor 写 |
| Session 审批 | SessionActor；bot-owned 由 owner Bot 中介 | Gateway/UI/A2A/Bot | SessionActor 写 |
| Artifact | ArtifactStore | Turn/Session/UI | 内容寻址，不可变 |
| Memory | MemoryStore | Bot/Session | 按 scope 单写 |
| 密钥 | SecretStore | provider/MCP/A2A | 只读解析，不进事件 |

**基数**：

```text
AgentSpec 1 ── N AgentActor        （版本 × 节点）
AgentSpec 1 ── N Session
Session   1 ── N Turn              （最多一个 active）
Turn      1 ── 1 A2A Task
Bot       1 ── N BotThread
BotThread 1 ── N BotTurn
Bot       N ── M Session           （owner 元数据，不是生命周期）
Supervisor 1 ── N Session/Bot/Node
Node      1 ── N Session           （home 节点）
```

**硬规则**：

- `SessionLog` 是唯一写入；`TranscriptStore` 只是投影，禁止双写。
- `BotThread` 事件由单写入点 + 单调 `seq`；IM 视图只是投影，禁止双写。
- `AgentActor` 只返回 `Arc<ResolvedAgent>` 快照，不代理每次工具调用。
- Bot/Agent 可以持有 `SessionHandle`；Bot 可以是 Session 的 **owner**（归属/记忆/审批），
  但生命周期仍由 Supervisor/SessionActor 管理。`owner ≠ lifecycle`。
- 只有 Supervisor 能创建/停止/迁移 Session。
- Bot turn 只读；执行工具只存在于 SessionTemplate。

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
 ├─ BotActor(bot A, thread T)   只读认知 turn / BotThread 日志
 │    ├─ BotThreadWriter(T)     单写 / seq
 │    ├─ BotDirectory           可见性 / 层级查询
 │    └─ SessionHandle(s1)      委派句柄，不拥有生命周期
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
  id, agent_ref, environment,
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
  kind: AgentRun|Compact|Review|CodeMode,
  input, budget, epoch,
  state, profile,
  created_at
}
```

`BotTurn` 是独立的只读认知 turn，不复用这个 `Turn`/`TurnKind` 状态机。

Turn 是状态机，不是循环。循环是 `TurnExecutor` 的一种实现。

### 5.5 BotActor

**负责**：一个 `(bot_id, thread_id)` 的只读认知 turn；采样上下文、检索、回复、
给其他 Bot 发消息、委派 Session、写自己的记忆。

**不负责**：持有 Session transcript、创建/停止 Session 生命周期、写文件/执行命令、长期上下文累积。

- 每个 `(bot_id, thread_id)` 一个 BotActor；mailbox 串行；thread 是持久数据，actor 可重建。
- 所有 durable BotThread 事件经 `BotThreadWriter`（每 thread 独占 seq）；BotActor 不直接 append。
- 每条消息一个 `BotTurn`；turn 状态独立于 Session `Turn`；无跨 turn 上下文继承。
- 工具只读：发现（Bot/Session/Project）、`memory.search/remember`、`reply`、
  `send_bot_message`、`dispatch_session/ensure_session`、`resolve_session_approval`。
- 不能写文件/执行命令；执行工具只存在于 SessionTemplate。
- 对使用者只能回复，不能主动开新话题；未来定时任务是触发式 turn。
- 社会规则：level 数值越大权威越高，向同级或更低发起、接收同级或更高，回复永远允许；
  visibility = public/scope/private；没有 `-1`/特殊根 Bot；Bot 没有外部 owner。
- Bot-to-bot：每条消息是接收方的新 turn；没有共享 turn。
- 层级/可见性由 BotDirectory 在服务端校验；不靠提示词。
- 记忆：Bot turn 结束总是提取候选；Session turn 结束可选，默认关闭。
- 停止：`StopBotTurn { turn_id, stop_derived_sessions }`；默认停派生 Session，
  Bot-to-bot 子 turn 只收 `parent_stopped`。
- 详细协议见 [BOT.md](./BOT.md)。

### 5.6 SupervisorActor

**负责**：目录、生命周期、放置、排空、节点成员、配额。  
**不负责**：模型、工具、token、对话历史。

- 目录：agents、sessions、bots、bot_threads、nodes、projects、tasks、bindings。
- 生命周期：注册 AgentSpec、注册/读取 BotProfile、EnsureSession、ArchiveSession、Drain、Shutdown。
- Bot 目录：`BotRegistry` 持久化 profile；`BotDirectory` 提供 level/visibility/scope 过滤；
  BotActor 按 `(bot_id, thread_id)` 懒创建。
- Session owner：owner 元数据（user/project/bot/system）在创建时写入；生命周期仍归 Supervisor。
- Session 审批：bot-owned Session 先交给 owner Bot，由 Bot 按 SessionTemplate policy 处理或
  通过回复询问使用者；user/project Session 保持原审批路径。
- 放置：local/remote、sticky home、能力约束；v1 不自动迁移。
- 监督：AgentActor/NodeActor/MCP host 用 kameo supervision；Session 用显式恢复。
- 根保护：SupervisorActor 由 `RootGuard`/`openbot-supervisord` 拉起。
- 读请求走 store/read model，不全部打 actor mailbox。
- 目录持久化：`SessionRecord`/`AgentRegistry`/`BotRegistry`/`BotThreadIndex`；启动重建。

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
| `RegisterBot(BotProfile)` | 注册 Bot 新版本 | 是（content_hash） | 不创建 thread |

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
| `RegisterBot(BotProfile)` | 注册/新增版本 | content_hash 幂等；不改旧版本 |
| `GetBot/ListBots` | 读取目录/发现卡 | 走 BotRegistry；按 visibility/scope 过滤 |
| `OpenThread(bot, participants)` | 创建/返回 BotThread | 幂等；thread 独立于 Session |
| `Ingest(BotMessage)` | 新消息；立即 Accepted | 每条消息一个 BotTurn |
| `SendBotMessage(target, message)` | Bot-to-bot | 服务端校验 level/visibility；创建目标 turn |
| `StopBotTurn(turn_id, stop_derived_sessions)` | 停当前 turn | 默认停派生 Session；子 turn 只通知 |
| `ResolveSessionApproval(session, approval, decision)` | Bot 中介审批 | first wins；受 template policy 约束 |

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
使用者/其他 Bot 消息 → BotActor.Ingest
  1. 立即 Accepted（thread seq 分配）
  2. BotContextBuilder：私有 soul + 当前 turn envelope + 最近消息
     + 可见 Bot 发现卡 + 最近 3 个自有 Session 摘要 + 记忆 top-K
  3. 模型只读工具循环（search/read/reply/message/dispatch/remember）
  4. BotDirectory 校验 target level/visibility；SessionTemplate 校验委派权限
  5. 回复/发消息/委派/写记忆；动作写入 BotThread 事件
  6. 停止是 per-turn；默认停派生 Session，子 turn 收 parent_stopped
```

Bot 的上下文每个 turn 重建，不继承上一条消息的推理；连续性感来自记忆和摘要。
详细协议见 [BOT.md](./BOT.md)。

### 7.3 A2A

```text
Client → A2A Gateway → EnsureSession(contextId) → SessionActor.Enqueue
       ← Task(SUBMITTED/WORKING) → SSE TaskStatus/Artifact updates
```

- `contextId` = `session_id`；`taskId` = Turn id。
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
- Bot 恢复 BotThread 事件（seq/replay）和未完成 BotTurn = Stopped；下一条消息重新采样上下文，不继承推理。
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
| `BotCognition` | soul + 发现卡 + 最近消息 + 记忆 + 最近 Session | `BotToolLoop`（只读） | 可配置 | thread durable / turn ephemeral | reply/message/dispatch |
| `AgentRun` | transcript + prompt + tools + skills | `ModelToolLoop` | 可配置 | durable | `TurnOutcome` |
| `Compact` | transcript 尾部 + 摘要指令 | `ModelOnly` | 1 轮 | durable | 摘要 |
| `Review` | diff + rubric | `ModelOnly` | 1 轮 | durable | review |
| `CodeMode` | 工具目录 + 脚本 | `Script` | 指令/时间预算 | durable | 工具结果 |

共享 `TurnRuntime`，不共享 actor 身份。旧 `BotRoute`/`BotDecision` 是路由器遗留，M10 移除；BotTurn 使用独立的只读 host，不复用 Session `Turn` 状态机。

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
    index: u32,
    response: ModelResponse, // items/stop/usage/metrics/provider_state
}
```

- `response.items` 是权威输出，保留 ordered reasoning/assistant/backend tool；不要用聚合字段重建。
- `reasoning_signature` 与 provider 原始块进 `ProviderState`，兼容 Anthropic thinking、OpenAI reasoning item。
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
- 记忆 scope 由运行时策略解析：Bot 始终使用 `Bot` scope；Session 附带 `Project` scope 仅当
  `ProjectRecord.memory_enabled` 为真。每 turn 重读项目记录，开关切换无需重启会话。
- 注入文本有字符上限（默认 8k，约 2k token）；超预算按 §8.6 先裁旧 turn，再整体丢弃 memory，
  最后只保留最近输入。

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

- Bot 委派 Session：`parent_turn_id` 关联；Session turn 记录 `parent_bot_turn_id`。
- Bot-to-bot 消息：接收方的 BotTurn 记录 `parent_turn_id`；链上可回放。
- 父 turn 两种策略：
  - `Dispatched`：立即完成，返回子 turn/session handle；
  - `WaitChild`：有界等待子 turn，再汇总。
- 父 turn 停止：`stop_derived_sessions` 默认 true；Bot-to-bot 子 turn 只收 `parent_stopped`。
- 不把一个 A2A task 横跨两个 actor；用 `trace_id` + `parent_turn_id` 关联。
- 子 turn 失败不自动重试父 turn；父 turn 决定降级/重派。

---

## 9. 事件、日志与一致性

### 9.1 Durable vs Ephemeral

| 类型 | 示例 | 落盘 | seq | 用途 |
|---|---|---|---|---|
| Durable | UserInput、TurnStarted、AssistantStep、ToolCall、Approval、ToolResult、TurnCompleted、Compaction、BotMessage、BotTurnStarted、BotTurnCompleted、BotTurnStopped | 是 | 是 | 回放、A2A、审计、恢复 |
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
- `TranscriptStore`：用户可见消息投影；异步、幂等、按 `seq` 更新。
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

- `v` 是事件 schema 版本；当前写入 v2，replay 接受 v1..=v2，v1 显式 upcast；replay 用 upcaster。
- 不允许改变已有字段语义；只加字段或新版本。
- AgentSpec/prompt/tool schema 都有 `content_hash`，进事件。
- 旧日志在新 binary 上必须能 replay；不能则阻止升级或显式迁移。

### 9.7 BotThread 事件与停止

- BotThread 事件由参与者 BotActor 逻辑写入、BotThreadWriter 独占 append；`seq` 每 thread 单调。
- Durable：`ThreadStarted`、`MessageAppended`、`TurnQueued`、`TurnStarted`、`BotAction`、
  `TurnCompleted`、`TurnFailed`、`TurnStopped`、`ParentStopped`、`SessionStopped`、`ChainLimitReached`。
- Ephemeral：`ThinkingDelta`、`ToolProgress`、`StatusText`。
- stop 是普通 durable 事件：`turn.stop_requested` / `turn.stopped`；派生通知 `parent_stopped`。
- IM 视图是 thread 日志的投影；不可双写。
- 未完成 BotTurn 重启后写 `TurnStopped{reason=Interrupted}`；不自动重发。

---

## 10. 存储

### 10.1 接口

| 接口 | 职责 | 默认实现 |
|---|---|---|
| `SessionLog` | append/replay/snapshot | 每 session 分段 append 文件 + group commit |
| `TranscriptStore` | 用户可见消息投影 | SQLite（WAL） |
| `SessionRecordStore` | 目录索引、会话名、项目归属 | SQLite（WAL，`data/openbot.db`） |
| `ProjectStore` | 项目目录（名称、根目录） | SQLite |
| `AgentRegistry` | AgentSpec 版本 | SQLite + 文件资产 |
| `BotRegistry` | BotProfile / 发现卡 / 层级可见性 | SQLite |
| `BotThreadStore` | BotThread 索引 + 事件日志 | SQLite 索引 + JSONL 事件 |
| `RoutingStore` | conversation→session 绑定（deprecated，M10 迁移） | SQLite |
| `TaskStore` | A2A task/幂等 | SQLite |
| `MemoryStore` | 长期事实/召回 | 按 scope 分目录的 `facts.jsonl` + `MEMORY.md` / `memory_summary.md` |
| `ArtifactStore` | 大输出/文件 | 本地内容寻址目录/S3 |
| `SecretStore` | 密钥引用 | env/keyring |

热日志不压缩，保证 append 和顺序 scan；轮转后的冷段可压缩；snapshot 用 zstd。

**为什么目录进 SQLite、事件留在 JSONL**：事件是 append-only 真相源，顺序写 + replay 用 JSONL 最直接；
但“有哪些 session、叫什么、属于哪个项目”是可查询目录，启动时扫目录既慢又无法按项目/状态过滤。
SQLite 只存目录索引（id/name/project/status/spec_json），不存 token、事件正文或 reasoning；
`spec_json` 保留完整 `SessionSpec`，因此目录仍可从日志+记录重建。旧版 `record.json` 在启动时
一次性导入，已有 id 不覆盖；迁移失败不阻止服务启动日志写入，但会阻止目录创建（fail fast）。

BotThread 同理：消息/turn/停止事件是 append-only 真相源，留在 JSONL；thread 索引、参与者、
最近 seq、BotProfile、发现卡和层级/可见性元数据放 SQLite。SQLite 不存 BotThread 事件正文。

### 10.2 一致性

- 日志是唯一真相源；投影可重建；目录可重建。
- 禁止双写：SessionActor 不直接写 TranscriptStore；投影器消费日志。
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
- 约束：cwd、`writable_roots`、env scrub、网络策略（默认 restricted）、进程时间。
- 平台后端独立成 crate：`openbot-sandbox-mac`（Seatbelt）、`openbot-sandbox-linux`
  （bubblewrap + Landlock/seccomp helper）、`openbot-sandbox-win`（MXC；AppContainer 后备）。
  组合根按 target 引入对应包；`DangerFullAccess` 之外缺后端时 fail closed。
- `exec_command`：命令经平台后端包装后执行；`write_stdin` 的进程会话按 session scope 命名，不能跨会话续接。
- `apply_patch`：`read_only` 下拒绝；路径按规范化后的父目录检查，symlink 逃逸拒绝。
- 提权：`sandbox_permissions=require_escalated` 或 `with_additional_permissions` 必须审批；
  `request_permissions` 的批准结果是 **session 级**的，合并进后续所有工具的 `SecurityProfile`
  （exec_command 的沙箱、apply_patch 的允许根、view_image 的读取根），不会每条命令重新申请。
- 命令安全：`openbot-tools::command_safety` 移植 codex 的只读白名单与危险命令识别
  （`is_known_safe_command` / `is_dangerous_command`）。已知安全命令可跳过审批；
  `rm -f`、`find -delete`、`git`（仓库可执行 helper）等永远不自动批准；
  用户批准过的非危险命令前缀按 session 缓存，后续同前缀不再重复审批。

沙箱能力矩阵（当前实现）：

| 能力 | macOS（Seatbelt） | Linux（bwrap） | Windows（MXC / AppContainer） |
|---|---|---|---|
| 文件写 allowlist | `subpath` + writable root 锚点保护 | 只读根 + `--bind` | MXC `readwrite_paths`；AppContainer 授予 SID |
| 文件读 | 全盘可读 + `unreadable_globs` deny + 敏感目录 deny | `--ro-bind / /` + glob mask | MXC 读根；AppContainer 读 cwd/显式根 + 系统自带 ACE，deny ACE 拒绝敏感路径 |
| 网络 | 默认 deny；allowlist 只放行本机代理端口 | 默认 `--unshare-net`；allowlist fail closed | 断网/全网络；allowlist fail closed |
| 进程退出清理 | `setsid` + 进程组 `kill(-pgid)` + Drop 兜底 | `--die-with-parent` + `--unshare-pid` | MXC 容器生命周期；AppContainer Job `KILL_ON_JOB_CLOSE` |
| CPU/内存/进程数限额 | `RLIMIT_CPU/AS/NPROC` | Landlock helper 同左 | 未实现（显式拒绝 MXC 的限额组合） |
| in-process 工具 | apply_patch 用 `openat + O_NOFOLLOW` 逐级打开 | 同左 | 同左（Unix 专属） |
| PTY | `posix_openpt` + `TIOCSCTTY`，真实 PTY | 同左 | 暂不支持 `tty=true`，显式返回错误 |
| Unix socket allowlist | 无 | 无 | 不适用 |
| env scrub | PATH/HOME/LANG/TERM/USER/LOGNAME/SHELL/TMPDIR | 同左 | 追加 SYSTEMROOT/COMSPEC/PATHEXT/TEMP 等 |

Windows 细节：

- `Mxc` 是首选；启用 `openbot-sandbox-win` 的 `mxc` feature 且系统 `probe` 成功时使用 MXC
  ProcessContainer。probe 失败或未启用 feature 时自动退到 AppContainer 后备。
- AppContainer 后备每条命令创建独立 profile/SID，按根目录加 ACL，结束恢复原 DACL；
  deny glob 展开成 deny ACE。ACL 在助手被强杀时可能残留，只影响该临时 SID。
- Windows 无法按目标域名/端口限流；`network_allow` 非空时 fail closed，不静默降级为全网络。

### 11.3 审批

- 策略：`Never | OnRisk | Always | PerTool`。
- 风险输入：命令、路径、网络、写、删除、密钥、MCP 工具。
- 超时 deny；取消时无 resolver；审批审计不可篡改。
- UI 必须展示参数摘要和风险；不能只显示“允许/拒绝”。
- `request_user_input` 复用审批：一次审批承载 1–3 个问题，reason 承载回答；审批卡提供文本输入。
- `ApprovalPolicy::Never` 下显式提权（request_permissions/sandbox_permissions）直接拒绝，不静默执行。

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

### 11.6 Bot 只读与审批中介

- Bot turn 的 ToolRegistry 只含只读/专属工具；写/exec 工具不可见，不能靠 plugin/MCP/code mode 绕过。
- 层级/可见性由 BotDirectory 服务端强制：`bot_not_visible`、`bot_level_denied`。
- Session 审批：bot-owned Session 先交给 owner Bot；Bot 只能在 SessionTemplate policy 内批准，
  超出必须通过回复问使用者；user/project Session 保持原审批路径。
- 使用者可读全部 Bot 记忆；Bot 的检索按上下文配方采样；发现卡是默认跨 Bot 面。
- 停止是操作，不是权限：使用者可停当前 BotTurn；默认停派生 Session。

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

这些是目标，必须用基准校准；不达标不放行。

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

### 13.1 模型协议层

本节定义协议层的最终契约。实现顺序与当前进度见 [roadmap.md](./roadmap.md)。

#### 13.1.1 问题清单

| # | 风险 | 后果 | 设计对策 |
|---|---|---|---|
| 1 | 有损归一化：只留 text/tool_calls | thinking/signature、hosted tool、图片、有序 item 丢失，多轮无法回放 | 规范 `ModelItem` 有序列表 + `ProviderState` 原样保存 |
| 2 | 隐藏重试 | 重复文本、重复计费、UI 状态错乱 | adapter 单次请求；TurnWorker 重试；错误带 phase |
| 3 | 终态重复或缺失 | turn 卡死、UI 永远 running | 终态恰好一次；之后不再发事件 |
| 4 | 能力差异 | 静默降级或 provider 400 | `ModelCapabilities` 预检；显式降级/拒绝 |
| 5 | 流中断/取消 | HTTP task 泄漏、turn 挂起 | CancellationToken + 四类 timeout + abort-on-drop |
| 6 | 背压 | 慢订阅者拖垮 provider 读取/OOM | 有界通道 + delta 合并；只丢 ephemeral |
| 7 | 错误分类丢失 | 该重试的不重试、不该重试的狂重试 | `ModelError { kind, phase, retryable, retry_after }` |
| 8 | 本机路径/vendor 漂移 | 换机器不可构建 | git pin / fork / vendor；禁止机器路径 |
| 9 | Responses 协议差异 | 契约未覆盖时会偏离 Chat/Messages | mock/contract + 可选 live smoke |
| 10 | 密钥泄漏 | 日志/错误带 key | Debug/Display redaction；禁止把 header 写入事件 |
| 11 | schema 漂移 | 旧事件/旧状态无法重放 | canonical `SCHEMA_VERSION` + 加法演进 |
| 12 | 热路径开销 | TTFT/吞吐退化 | 共享 HTTP/2、零拷贝、delta 合并、不逐 token 落盘 |

#### 13.1.2 分层与职责

```text
TurnWorker
  └─ ModelProvider（端口）
       └─ ModelAdapter（协议映射 + 能力声明）
            └─ grok SamplingClient / stream_*
                 └─ HTTP / SSE
```

| 层 | 负责 | 不负责 |
|---|---|---|
| `openbot-model` | 规范会话、请求、事件、错误、能力 | HTTP、鉴权、grok 类型 |
| `openbot-model-grok` | Chat/Responses/Messages 映射；grok 类型只在内部 | 会话、turn、工具执行、重试 |
| `TurnWorker` | 重试、预算、取消编排、落事件 | HTTP/SSE 解析 |
| grok sampler | HTTP、SSE、协议解析、usage 聚合 | 我们的会话语义 |

**硬规则**：grok 类型不得越过 `openbot-model-grok`；core 不依赖任何 provider crate。

端口契约：

```rust
#[async_trait]
pub trait ModelProvider: Send + Sync {
    fn capabilities(&self) -> &ModelCapabilities;

    async fn stream(
        &self,
        request: ModelRequest,
        cancel: CancellationToken,
    ) -> Result<ModelEventStream, ModelError>;
}

type ModelEventStream = Pin<Box<dyn Stream<Item = ModelEvent> + Send>>;
```

- `stream()` 的 `Err` 只用于 preflight/建流前错误（含建连与 HTTP 状态）；流内错误走 `Failed` 事件。
- `capabilities()` 是不可变声明；adapter 构造后不再变化。
- `cancel` 必须贯穿连接、读流和 decode；drop stream 等价取消。

#### 13.1.3 规范会话模型

不再用 `ChatMessage { role, content }` 作为主模型。它只能表达“文本 + 一轮工具”，无法表达 thinking、hosted tool、图片和有序 item。

```rust
enum ModelItem {
    System { text: String },
    User { parts: Vec<ContentPart> },
    Assistant {
        content: String,
        tool_calls: Vec<ModelToolCall>,
        provider_state: Option<ProviderState>,
    },
    ToolResult {
        tool_call_id: String,
        parts: Vec<ContentPart>,
        is_error: bool,
    },
    Reasoning {
        text: String,
        signature: Option<String>,
        provider_state: Option<ProviderState>,
    },
    BackendToolCall { provider_state: ProviderState },
}

enum ContentPart {
    Text(String),
    Image(ImageContent),
}

struct ImageContent {
    media_type: String,
    source: ImageSource,
}

enum ImageSource {
    Url(String),
    Base64(String),
}

struct ProviderState {
    protocol: ModelProtocol,
    model: String,
    adapter_version: String,
    kind: String,
    schema: u16,
    payload: serde_json::Value, // 不透明，原样回传
}
```

规则：

- `Vec<ModelItem>` 的顺序就是 provider 看到的顺序；reasoning 是 assistant 的兄弟项，不塞进 assistant。
- `ContentPart`/`ImageSource` 的 newtype variant 必须用 adjacent tagging（`type` + `content`）：
  internally tagged 无法序列化 `Text(String)`，会让日志/SSE 在含图片或文本 part 时失败。
- 多个 `System` 合法；Chat 逐条映射，Messages 合并为 system blocks，Responses 走 instructions/system items。
- `ProviderState` 保存无法中立表达的字段（Responses reasoning item、hosted tool payload、Anthropic thinking 原始块）；adapter 优先原样回传，缺失时再从 text/signature 重建。
- `ProviderState` 只在同 protocol + 同 model + 同 adapter schema 下有效；跨协议/跨模型/跨 adapter 切换时必须显式转换或丢弃，不能把旧状态塞给新 provider。
- `ToolResult` 支持文本 + 图片；`is_error` 只在 provider 支持时上送，否则 adapter 必须把错误写进 content，不能丢。
- 多个 `System` 合法；如果 provider 只支持单 system，adapter 合并并发送 `Diagnostic::Degraded`。
- 缺失 tool_call id 时 adapter 合成稳定 id，tool result 必须复用同一 id；不能依赖 provider 补。
- 未知字段进 `ProviderState`，不静默丢弃；无法映射时返回 `UnsupportedCapability`，不假装成功。

这与 grok 的 `ConversationItem` 一一对应：`System/User/Assistant/ToolResult/Reasoning/BackendToolCall`。adapter 只做机械映射。

终态响应也必须完整，不能只给 `text + tool_calls`：

```rust
struct ModelResponse {
    items: Vec<ModelItem>,              // 权威输出；含 reasoning/backend tool
    stop: StopReason,                   // EndTurn/ToolUse/MaxTokens/StopSequence/ContentFilter/Pause/Unknown
    stop_message: Option<String>,
    raw_stop_reason: Option<String>,
    stop_sequence: Option<String>,
    message_id: Option<String>,
    usage: Option<ModelUsage>,
    cost_usd_ticks: Option<i64>,
    metrics: ModelMetrics,              // TTFT/TTLB/chunk 数
    provider_state: Option<ProviderState>,
}

struct ModelUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
    total_tokens: u32,
    reasoning_tokens: u32,
    cached_prompt_tokens: u32,
    cache_creation_prompt_tokens: u32,
}

struct ModelMetrics {
    ttft_ms: Option<u64>,
    ttlb_ms: Option<u64>,
    chunk_count: u64,
}
```

`ModelResponse.items` 只含输出侧（`Assistant`/`Reasoning`/`BackendToolCall`），不回填输入侧的 System/User/ToolResult；输入由调用方保留，避免双写和重复。

#### 13.1.4 请求模型

```rust
struct ModelRequest {
    items: Vec<ModelItem>,
    tools: Vec<ToolDefinition>,
    tool_choice: ToolChoice,
    params: SamplingParams,          // max_tokens/temperature/top_p/stop/reasoning_effort
    length_policy: LengthPolicy,     // Fail | CompleteToolCalls | CompletePartial
    response_format: Option<ResponseFormat>, // JSON schema / native structured output
    hosted_tools: Vec<HostedTool>,   // web_search 等；能力门控
    cache: CacheHints,               // prompt_cache_key / breakpoints
    metadata: RequestMetadata,       // trace_id/conversation_id/request_id/timeout
}

struct SamplingParams {
    max_tokens: Option<u32>,
    temperature: Option<f32>,
    top_p: Option<f32>,
    stop: Vec<String>,
    reasoning_effort: Option<ReasoningEffort>,
}
```

请求规则：

- `max_tokens`/`temperature` 由请求覆盖 client 默认值；adapter 负责 `max_tokens` vs `max_completion_tokens` 的协议差异。
- `length_policy` 显式：`Fail | CompleteToolCalls | CompletePartial`；默认按 profile 选择，不硬编码。
- `prompt_cache_key`、cache breakpoints 只在 capability 支持时发送；否则忽略并记录 `Diagnostic`。
- 结构化输出：原生支持则发 schema；Messages 走 grok 的 StructuredOutput tool；都不支持则预检失败。
- hosted tools 只在 `capabilities.hosted_tools` 允许时发送；否则降级为本地工具或拒绝。
- 不在请求里放 API key、tenant secret、完整文件内容；密钥只存在于 client 配置。

工具形态必须覆盖 codex 的 `ToolSpec`，不能只支持 JSON function：

```rust
enum ToolDefinition {
    Function { name: String, description: Option<String>, parameters: serde_json::Value },
    Freeform { name: String, description: Option<String>, format: FreeformFormat },
    Namespace { name: String, description: Option<String>, tools: Vec<ToolDefinition> },
}

enum HostedTool {
    WebSearch { filters: Option<serde_json::Value> },
    // 扩展位：XSearch / CodeInterpreter / ToolSearch
}
```

规则：

- `Freeform`（例如 codex 的 apply_patch）只在 provider 支持时发送；Messages 等不支持时降级为 JSON function schema，并记录 `Diagnostic::Degraded`。
- `Namespace` 优先原生命名空间；不支持时按稳定规则扁平化（例如 `namespace__tool`），不能静默改模型看到的工具名。
- `ToolSearch`/hosted web search 只在 capability 允许时启用；否则使用完整工具目录或本地工具，必须显式。
- `ToolChoice::Required/Function` 也要看 `tool_choice_modes`；不支持时预检失败或降级为 `Auto`，不能悄悄忽略。
- 工具参数是模型生成的 JSON 字符串；adapter 不解释、不修复，TurnWorker 负责解析/校验/审批。

#### 13.1.5 能力协商

每个 adapter 必须声明：

```rust
struct ModelCapabilities {
    protocol: ModelProtocol,
    model: String,                   // 能力按 model 变，不只按 protocol
    streaming: bool,
    tool_calls: bool,
    streaming_tool_calls: bool,
    parallel_tool_calls: bool,
    tool_choice_modes: ToolChoiceModes, // Auto/None/Required/Named
    freeform_tools: bool,
    tool_namespaces: bool,
    tool_search: bool,
    reasoning: ReasoningSupport,     // summary/signature/encrypted/replay_required
    images: bool,
    hosted_tools: HostedToolMask,    // web_search/x_search/code_interpreter
    structured_output: StructuredOutputSupport, // native/via_tool/none
    prompt_cache: PromptCacheSupport,// automatic/key/breakpoints
    multiple_system: bool,
    max_context_tokens: u64,
    max_output_tokens: u32,
}
```

规则：

- `ModelProvider::stream` 先做 preflight：请求里的每个能力都被声明支持；否则返回 `UnsupportedCapability`，不发出 HTTP。
- 允许的降级必须显式：例如 Messages 上 freeform `apply_patch` → JSON function schema；Messages 上 hosted web_search → 本地 `web_search` 工具或拒绝。
- 降级发 `Diagnostic { kind: Degraded, ... }`，不静默。
- 能力声明是 adapter 的契约测试对象：声明支持的能力必须有 fixture 测试；声明不支持的必须测试拒绝。

#### 13.1.6 流事件生命周期

```text
Started
  → ResponseStarted?        // headers/message_start，含 message_id/model/initial usage
  → Delta*                  // Text / Reasoning / Narration，带 item/part index
  → ToolCallDelta*          // 按 tool_index 聚合
  → BackendToolCallStarted/Completed*
  → Completed { response }  // 唯一成功终态
  → Failed { error }        // 唯一失败终态
```

```rust
enum ModelEvent {
    Started { request_id: String, model: String },
    ResponseStarted { message_id: Option<String>, model: Option<String>, input_tokens: Option<u64> },
    Delta { item_index: u32, part_index: u32, channel: DeltaChannel, text: String },
    ToolCallDelta { tool_index: u32, id: Option<String>, name: Option<String>, arguments_delta: Option<String> },
    BackendToolCallStarted { call_id: String, name: String },
    BackendToolCallCompleted { call_id: String, name: String, result: Option<serde_json::Value> },
    Completed { response: Box<ModelResponse> },
    Failed { error: ModelError },
    Diagnostic { kind: DiagnosticKind, payload: serde_json::Value },
}

enum DeltaChannel { Text, Reasoning, Narration }
```

规则：

- **恰好一个终态**：`Completed` 或 `Failed`，之后不再发任何事件。
- `Completed.response.items` 是权威；delta 只是实时展示。重连/回放以 `ModelResponse` 为准。
- `Delta` 必须带 `item_index/part_index`；文本/推理/叙述分开，`Narration` 不混进 `Text`。
- `item_index` 对应 `Completed.response.items` 的下标；`part_index` 是 item 内 content 顺序；`tool_index` 是 assistant `tool_calls` 的下标。
- `item_index` 是流式预测值：Responses 的 backend tool 若在文本之后才出现，早先 delta 不回溯改号；`Completed.response.items` 始终是权威。
- `ToolCallDelta` 的 `id/name` 可能只在首块出现；最终以 `Completed.response` 的完整 tool_calls 为准。
- `ResponseStarted` 可选；provider 不提供时跳过，但 `Started` 必须先于任何 delta。
- `Diagnostic` 承载 provider metadata、图片被剥离、doom-loop 信号、降级；不属于会话内容。请求期已知的降级可以先于 `Started` 送达。
- 消费者 drop stream = 取消；adapter 必须 abort HTTP，不留下后台 task。
- 取消且消费者仍在读：发 `Failed { kind: Cancelled }`；stream 已 drop 则不保证终态，由 TurnWorker 记录 Cancelled。
- 终态与取消竞争：第一个终态赢；终态后的取消是 no-op，迟到的 `Completed` 必须丢弃。
- 空响应：没有 text/tool_call/reasoning 且 provider 正常结束 → `Failed(EmptyResponse)`；provider 明确 content filter → `Completed { stop: ContentFilter }` 或 `Failed(ContentFilter)`，由 adapter 按 wire 语义二选一并固定。

#### 13.1.7 重试、取消、超时

**adapter 单次请求，不做隐藏重试。** grok 的 `Retrying` 事件只由 `SamplerActor` 发出；我们使用 Layer 1/2，必须显式承认这一点。

| 责任 | 归属 |
|---|---|
| 连接/首包/idle/总超时 | adapter 配置并执行 |
| 取消 token | 调用方传入；adapter select + abort |
| 重试次数/退避/jitter | TurnWorker |
| 首 token 前重试 | TurnWorker 允许（连接/429/5xx/超时） |
| 首 token 后重试 | 默认禁止；必须显式丢弃已展示内容并记录 retraction |
| 429 的 `Retry-After` | adapter 放进 `ModelError.retry_after`，TurnWorker 遵守 |
| context length | 不重试；TurnWorker 触发 compact |
| auth | 不重试；TurnWorker 可刷新凭据后显式重试 |

超时四类，全部可取消：

```text
connect_timeout
headers_timeout   // TTFT 上限
idle_timeout      // 两个 chunk 之间
total_timeout     // 单次 model request；turn 总预算在 TurnWorker
```

“首 token 后不重试”按 **first durable output** 判定：text/reasoning/tool_call delta 任一出现即算已输出；TurnWorker 不能静默重试。

取消语义：

- `CancellationToken` 触发 → 停止读流、abort request、释放连接；
- adapter 不发任何后续 delta；
- 若还能写事件，发 `Failed(Cancelled)`；否则由 TurnWorker 写 `Cancelled` 终态。

#### 13.1.8 错误分类

```rust
struct ModelError {
    kind: ModelErrorKind,
    message: String,
    phase: ErrorPhase,          // Preflight/Connect/Headers/Stream/Decode/Finalize
    retryable: bool,
    retry_after: Option<Duration>,
    provider_status: Option<u16>,
    provider_code: Option<String>,
    emitted_output: bool,       // 是否已向消费者发过 delta/step
}

enum ModelErrorKind {
    Auth, RateLimit, Timeout, Unavailable, InvalidRequest,
    ContextLength, ContentFilter, UnsupportedCapability,
    Protocol, EmptyResponse, Cancelled, Internal,
}
```

规则：

- `Preflight` 错误由 `stream()` 同步返回；不进事件流。
- 流内错误走 `Failed`；`phase` 告诉 TurnWorker 能否重试。
- `emitted_output=true` 时 TurnWorker 不得静默重试；否则会产生重复文本/重复工具调用。只能显式撤回并记录 retraction。
- 错误 `Display`/`Debug` 不含 key、Authorization header、完整请求体。
- 未知 provider 错误归 `Protocol`，保留脱敏后的 code/message。
- `ContentFilter` 不是 retryable；`EmptyResponse` 由 TurnWorker 按策略决定。
- `ContentFilter` 作为 provider stop reason 时走 `Completed { stop: ContentFilter }`；作为 API 错误体时走 `Failed(ContentFilter)`。同一 wire 语义只允许一种映射，adapter 固化并测试。
- 不把 provider 的原始错误字符串直接暴露给终端用户；UI 用稳定文案 + 下一步。

#### 13.1.9 流式、背压与性能

- **共享 HTTP**：`SamplingClient` 的 reqwest client 复用连接池；HTTP/2；TLS 预热；provider 支持时 zstd。
- **有界通道**：默认 128–256 个事件；生产者不得无限缓冲。
- **delta 合并**：文本/推理按 16–32ms 或 64 字符合并；首 token 不延迟。
- **只丢 ephemeral**：通道满时合并/丢弃 delta，发 `Diagnostic::Lagged`；`Completed/Failed`/tool 边界永不丢。
- **终态发送**：`Completed/Failed` 用 await send；消费者已关闭则 abort；不得因通道满而丢弃终态。
- **零拷贝**：`Arc<str>`/`Bytes`/`Arc<[ModelItem]>`；重试不 clone 全量会话。
- **不逐 token 落盘/过网/进 actor mailbox**；TurnWorker 只持久化 durable step/终态。
- **指标**：TTFT、TTLB、chunks、tokens/s、错误率、retry 次数、降级次数。
- **资源上限**：单响应、单事件、`ProviderState`、tool schema 都有字节上限；超限返回 `Failed(Protocol/InvalidRequest)` 或转 artifact，不能无限缓冲。
- **并发**：每 provider 有最大并发流 + circuit breaker；429 优先用 `retry_after`，不做无界并发重试。
- **大输出**：text 留在 response；artifact/大工具输出由上层截断 + 引用，adapter 不替上层决定。

#### 13.1.10 多协议差异矩阵

| 能力 | Chat Completions | Responses | Anthropic Messages |
|---|---|---|---|
| system | 多条 system message | instructions/system items | system blocks，多条合并 |
| tools | function | function/custom/freeform + hosted | tool_use/tool_result |
| freeform tools | 按 provider 能力 | custom | 降级 JSON function |
| tool search | 按 provider 能力 | 支持 | 不声明 |
| reasoning | `reasoning_content` | reasoning items + encrypted | thinking + signature |
| images | user content | input items | image blocks |
| hosted tools | 无 | web/x/code interpreter | 无（按 provider 能力） |
| structured output | native json_schema | native json_schema | 通过 StructuredOutput tool |
| prompt cache | provider 自动/隐式 | `prompt_cache_key` | cache_control breakpoints |
| stop 细节 | finish_reason | status/incomplete_details | stop_reason/stop_sequence |
| DeepSeek | ✅ `api.deepseek.com` | 不声明支持 | ✅ `api.deepseek.com/anthropic` |

协议差异只允许出现在 adapter 和 capability 表里，不允许出现在 `ModelItem` 语义里。

#### 13.1.11 稳定性不变量

1. 恰好一个终态；终态后零事件。
2. `Completed.response.items` 权威；delta 可重建。
3. 规范会话有序；不把 reasoning/backend tool 折叠进 text。
4. `ProviderState` 优先原样回传；不静默丢未知字段。
5. 不支持的能力在 preflight 失败，不发网络请求。
6. adapter 单次请求；重试只发生在 TurnWorker。
7. 取消/超时/断流都能释放 HTTP task，不泄漏。
8. 有界背压；慢消费者不拖垮 provider 读取。
9. 错误/日志/事件不含密钥。
10. canonical schema 只做加法；破坏性变更升 `SCHEMA_VERSION`。
11. 同一 fixture 的产物确定；golden 事件序列可回归。
12. 构建不依赖机器路径；只用 pin 的 git/fork 或 vendor。

#### 13.1.12 版本与便携性

- `ModelItem`/`ModelRequest`/`ModelResponse`/`ModelEvent` 都有 `SCHEMA_VERSION`；serde tag 稳定；新增字段必须可选。
- canonical enum/struct 用 serde tag 稳定版本；新增字段必须可选，新增 variant 需兼容策略（`#[non_exhaustive]` 或显式 schema 版本）。
- `ProviderState` 带 `schema`，adapter 升级时可 upcast；无法识别时保留，不解释。
- 每个 adapter 暴露 `adapter_version` + `capabilities_hash`，进事件/诊断，便于排障。
- 依赖来源只允许两种：
  1. **pin rev 的 git dependency**（开发/CI）；
  2. **vendor 最小闭包**（发布/离线）。
- 禁止 `/Users/...`、`../grok-build` 这类机器路径进入 `Cargo.toml`。
- 上游 `xai-org/grok-build` 是只读镜像；推荐 fork 到自己仓库并 pin rev；`async-openai` 的 patch 同理。
- `Cargo.lock` 必须提交；CI 用 `--locked`；`cargo metadata --locked` 作为便携性门禁。
- Apache-2.0 NOTICE 随 vendor/fork 分发。

#### 13.1.13 测试矩阵

| 层 | 测什么 | 必须失败/覆盖 |
|---|---|---|
| 映射 | 每个 `ModelItem` ↔ grok `ConversationItem` | reasoning/signature、tool result、图片、backend tool |
| 请求 | 每个 capability 的 supported/unsupported | 不支持时 preflight 拒绝 |
| 事件 | 每个 `SamplingEvent` 的映射 | 终态重复、终态后事件、delta 乱序 |
| mock SSE | Chat/Responses/Messages | 文本、reasoning、tool call、tool result、多 system、图片 |
| 错误 | 401/429/500/超时/断流/空响应/content filter | 分类、retry_after、phase |
| 取消 | 首 token 前/后取消 | 无泄漏、无重复终态 |
| 背压 | 慢消费者/大输出 | 只丢 delta、终态可达 |
| live smoke | DeepSeek Chat/Messages；可选 Responses | 真实鉴权/SSE/usage |
| 便携性 | clean checkout + `--locked` | 无本机路径、可解析 |
| 性能 | TTFT 额外开销/流开销/内存 | 不回退 |

#### 13.1.14 扩展 checklist

新增协议：

1. 实现 `ModelAdapter`，声明 `ModelCapabilities`；
2. 双向映射 `ModelItem`/`ModelRequest`/`ModelResponse`；
3. 映射全部 `SamplingEvent` 或显式 `Diagnostic`；
4. 映射错误与 phase；
5. 添加 mock SSE fixtures 与 contract tests；
6. 添加可选 live smoke；
7. 记录 provider 差异与降级策略；
8. 不动 `openbot-model` 的既有语义；需要新字段时走 schema 加法。

新增能力（例如 hosted web search）：

1. 加 canonical variant + capability flag；
2. adapter 映射 + 不支持时的显式降级；
3. 事件/诊断映射；
4. golden test；
5. UI/A2A 投影；
6. schema 版本与文档。

**验收标准**：新协议/新能力只改 adapter + 测试 + 文档；`openbot-model` 的旧代码和 TurnWorker 不需要改。做不到，说明抽象还不对。

### 13.2 A2A（入/出）

- v1.0；先 JSON-RPC + SSE，gRPC binding 后置。
- Agent Card：name/description/skills/capabilities/security/supportedInterfaces。
- 方法：`SendMessage`、`SendStreamingMessage`、`GetTask`、`CancelTask`、`SubscribeToTask`。
- `contextId` = `session_id`；`taskId` = Turn；`messageId` 幂等。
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
| `tools::ToolSpec`（Function/Namespace/Freeform/ToolSearch/WebSearch） | `openbot-model::ToolDefinition` 同构；adapter 不支持时显式降级 |
| `core/tools/handlers/shell_spec.rs`（exec_command/write_stdin） | `openbot-tools::exec_command`：同一参数名、默认 yield、session_id 续接 |
| `apply-patch` Freeform + Lark grammar + JSON fallback | `openbot-tools::apply_patch`：codex 语法、`seek_sequence` 宽容匹配、`text_file` 行尾保留、顺序应用 |
| `core/tools/handlers/{plan,view_image,request_user_input,permissions}` | `openbot-tools::{plan,view_image,user_input,permissions}` |
| `core/tools/handlers/multi_agents*` + `agent/registry` depth | `openbot-tools::multi_agent` + `openbot-actors::subagent::ActorToolHost`；`spawn_agent` 必填 `task_name`，`max_spawn_depth` |
| `sandboxing/seatbelt*`、`linux-sandbox` | `openbot-tools::security`：macOS seatbelt（与 codex `.sbpl` 同步）、Linux bwrap；网络默认 restricted |
| `protocol/src/prompts/base_instructions/default.md` | `openbot-server/src/prompts/codex_default.md`（逐字） |
| `prompts/templates/permissions/*` | `openbot-server/src/prompt.rs` 组合 sandbox/approval 文本 |
| `code-mode` + `v8-poc` | `openbot-js` boa，接口对齐 |
| `rmcp-client` | `openbot-mcp`：rmcp 负责协议/传输，crate 只留目录、名称映射、risk 与内容转换 |
| `skills` | `openbot-skills`：serde_yaml frontmatter 解析对齐 codex parser |
| A2A（codex 无对应） | `openbot-a2a`：`a2a-lf` 提供 v1 wire/错误码，crate 只做 session/turn 投影 |
| `protocol/app-server` | 不作为 v1 依赖；可选 adapter 不属于 v1 |
| `rollout/trace` | durable event log |

规则：

- 工具 schema、apply_patch 语法、提示词文本逐字对齐时保留 Apache-2.0 归属。
- 提示词和 schema 用 golden test 锁版本；升级必须显式 diff。
- 模型族差异：OpenAI freeform 工具在 Anthropic 上降级为 JSON function schema。
- 不复制 codex 的内部架构；只对齐对外契约。

已知偏差（实现层，不改变对外契约）：

- grok conversation adapter 没有 custom-tool wire 形态，`apply_patch` 的 Freeform 定义在发送前
  降级为 `{"input": string}`；工具执行同时接受原始文本、`input` 和旧 `patch` 字段。
- `request_user_input` 复用审批通道：一次审批承载全部问题，`reason` 承载回答；不新增 durable
  事件/schema 版本。UI 只在审批卡多一个文本框。
- `update_plan` 校验并记录计划，但暂不投影到独立 UI 面板。
- Linux 沙箱优先使用系统 `bwrap`；缺失时使用同 crate 的 `openbot-linux-sandbox`
  Landlock/seccomp helper。两者都不可用时 fail closed，需显式 `danger_full_access`。
- `exec_command` 暴露 codex 同款 `sandbox_permissions`/`additional_permissions`/`justification`/
  `prefix_rule`；批准后把 `prefix_rule`（或完整 argv）写入 session 级命令前缀缓存，
  非危险命令的同前缀调用不再重复审批。危险命令不缓存。
- codex 对已知安全命令使用 `AutoApprove + SandboxType::None`；OpenBot 保留 `AutoApprove`，
  但仍套沙箱。原因：`unreadable_globs` 是本项目的读边界，`cat` 这类命令若脱离沙箱会绕过它。
  这是有意的安全收紧，不改变工具 schema/审批文案。
- Windows 沙箱优先 MXC；没有 `mxc` feature 或 probe 失败时退到 AppContainer 后备。
  codex 的 Elevated 是“独立助手 + 沙箱用户”模型；OpenBot v1 的 Elevated 用每命令 AppContainer
  + 受限 token 实现相同的“MXC 不可用时仍有隔离”语义，但没有管理员预配流程。
  Windows 暂不支持 `tty=true`，也暂不支持按域名/端口的网络 allowlist（fail closed）。
- Windows/macOS 的 `openbot-sandbox-*` 单测覆盖策略与真实边界；Linux helper 需要 Linux
  runner 才能跑真实 bwrap/Landlock 用例。
- A2A 只实现 v1 wire；v0.3 的 `taskId` 仅作为 `GetTask/CancelTask` 的入参别名保留。
- `view_image` 用 magic bytes 校验格式并与扩展名比对，但不解码/resize/sanitize；
  因此 `detail` 参数已从 schema 移除，而不是接受后忽略。

---

## 15. 上下文规则

| 上下文 | 构建者 | 数据来源 | 持久化 | 是否跨消息累积 |
|---|---|---|---|---|
| Session 上下文 | `SessionContextBuilder` | SessionLog/TranscriptStore + AgentSpec + memory + skills | 是 | 是 |
| Bot 上下文 | `BotContextBuilder` | soul + 发现卡 + 最近消息 + 记忆 + 最近 Session 摘要 + turn envelope | thread 事件 | 否（采样） |
| Agent 资产 | AgentActor | AgentSpec/文件资产 | 是 | 不适用 |
| 压缩摘要 | `Compact` turn | transcript 尾部 | 是 | 作为消息 |
| Code mode | Turn profile | 工具目录 + 脚本 | 事件 | 单 turn |

规则：

- Session 不向 Bot 要上下文；Bot 不向 Session 要内部状态。
- Bot 只读用户可见消息/摘要，不读 reasoning/tool trace。
- Memory 带 provenance；写入有 scope；不复制 transcript。
- Bot 记忆始终开启（Bot scope）；项目记忆默认关闭，项目开启后项目内 Session 注入并写入 Project scope。
- 跨 session 不共享对话上下文；需要共享时走 MemoryStore/Agent 级 memory scope。

---

## 16. 扩展点

| 想加什么 | 改哪里 | 不需要改 |
|---|---|---|
| 新工具 | `openbot-tools` 实现 `Tool` + 注册 | actors |
| 新模型协议 | `openbot-model-*` 实现 `ModelProvider` | core/actors |
| 新存储 | 实现 `SessionLog/TranscriptStore/...` | actors |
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
  openbot-store      SessionLog/TranscriptStore/SessionRecord/Project/SQLite 目录；BotThread 索引 + JSONL 日志
  openbot-sandbox-mac   macOS Seatbelt 策略与 argv（codex 同源）
  openbot-sandbox-linux bwrap argv + Landlock/seccomp helper
  openbot-sandbox-win   Windows MXC + AppContainer 后备
  openbot-actors     supervisor/agent/session/bot/node
  openbot-runtime    exec/file ops（sandbox 由上面三个平台 crate 提供）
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
core → model（只依赖规范数据类型；不引入 HTTP/IO）
core ← capabilities ← actors
model ← model-grok
store ← actors
core ← sandbox-* ← tools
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

`BotActor` 拆分：

```text
bot/
  actor.rs        旧 router（deprecated 兼容）
  worker.rs       旧路由 turn
  context.rs      旧路由上下文
  profile/
    actor.rs      (bot_id, thread_id) mailbox / 调度 / stop
    worker.rs     BotTurn 只读工具循环
    context.rs    soul/发现卡/记忆/最近 Session 的采样
    tools.rs      bot_search/session_search/remember/dispatch_session/send_bot_message
    chain.rs      ChainEnvelope + ChainLedger（链级 total 单点分配）
    messages.rs   Ingest/Stop/Derived/WorkerDone
    bus.rs        ProfileBotEvent
```

`directory.rs`/`approvals.rs` 尚未独立成文件：可见性/层级校验在 `profile/tools.rs`；
Session 审批中介已在 `profile/tools.rs` + `supervisor.rs` 落地（owner 校验、template policy、
user input reason）。BotThread 目录与日志分别在 `openbot-store/src/bot_thread.rs`、
`bot_thread_log.rs`。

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

- `${OPENBOT_DATA_DIR}/config.json`（camelCase）：bind/dataDir/workspace、agent（id/version/systemPrompt/tools/approval）、limits、security、mcp、skills、codeMode、a2a 限流。首次启动写骨架；`PUT /api/config` 校验后原子保存；bind/workspace 变更需重启生效。
- `${OPENBOT_DATA_DIR}/models.json`（camelCase，0600）：version、providers（id/name/api/baseUrl/apiKey/enabled/models）、defaults（defaultModel/fastModel）。模型唯一来源；供应商/模型/默认值只经设置 API 或该文件修改。
- 密钥：provider API key 以明文只存 `models.json`（权限 0600），读取接口按设置页 1:1 回传；tokens 仍在 env。密钥值不进入 AgentSpec/事件/日志。
- bootstrap env 只保留 `OPENBOT_BIND`、`OPENBOT_DATA_DIR`、`OPENBOT_WORKSPACE`、`OPENBOT_CONFIG`、`OPENBOT_MODELS`、tokens、remote；不再读取 provider/model/env-key 配置。
- `skills/*/SKILL.md`；`prompts/`；项目 `AGENTS.md`。
- 配置校验失败 fail fast；`models.json` 热更新失败保留旧快照，不静默清空。

### 18.2 目录

```text
data/
  sessions/{session_id}/log-*.jsonl
  sessions/{session_id}/snapshot-*.json.zst
  bot_threads/{thread_id}/events.jsonl
  artifacts/{sha256}
  openbot.db              # SQLite：session/project/bot/bot_thread 索引
  secrets/                # 只存权限受控的 ref
```

### 18.3 部署

- 单进程：`openbot-server`；bootstrap env 指向 dataDir/config.json/models.json。
- 控制面/worker：NodeActor 连接（`OPENBOT_REMOTE_LISTEN` / `OPENBOT_NODE_ID`）。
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

## 21. 已知限制与风险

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
| 协议层有损归一化 | thinking/hosted tool/图片丢失，多轮无法回放 | `ModelItem` + `ProviderState` 契约，contract tests |
| 依赖不可构建 | 换机器/CI 失败 | pin fork/vendor，`--locked`，禁止本机路径 |
| 无自动 failover | 节点故障中断 | v1 接受；自动 failover 不属于 v1 |

---

## 22. 关键决策

| # | 决策 | 理由 | 备选 |
|---|---|---|---|
| D1 | AgentSpec 与 AgentActor 分离 | 定义不可变、可版本化；宿主可重启 | 一个 AgentActor 既定义又运行 |
| D2 | Session 拥有日志，Bot/Agent 只引用；Bot 可作 owner 元数据，但不管理生命周期 | 避免级联故障；支持远程/迁移；owner ≠ lifecycle | Bot/Agent 拥有 Session 生命周期 |
| D3 | Turn 是有界契约，不是循环；Session/Compact 共用 runtime，BotTurn 独立 | 只读认知与写执行不混状态机 | 一个通用 agent loop/一个 Turn 类型 |
| D4 | AgentActor 返回 `Arc<ResolvedAgent>` | 避免每工具一跳；重启不影响会话 | 每次工具调用走 AgentActor |
| D5 | 单写入点 + group commit | 线性一致 + 吞吐 | 多写 + 冲突解决 |
| D6 | Durable/Ephemeral 分离 | 日志不膨胀；实时流不落盘 | 所有 token 落盘 |
| D7 | A2A 只做边界 | 内部 typed actor 更快 | A2A 做内部总线 |
| D8 | 模型协议 vendor grok-build | 不重复写三套 HTTP/SSE；已验证可复用 | 自写 adapter |
| D9 | Boa 只做 code mode/插件 | Rust 原生；避免多 runtime | V8/QuickJS |
| D10 | 本地优先，远程后置 | 先稳定单机数据面 | 一开始分布式 |
| D11 | 自更新 = drain+restart+replay | Rust 无稳定热加载 | 热补丁/动态库 |
| D12 | v1 不做自动 failover | 避免假共识/脑裂 | lease + 共识 |
| D13 | 规范会话模型照搬 grok 的 `ConversationItem` 语义 | 不丢 reasoning/hosted tool/图片；减少两套模型漂移 | 继续扩 `ChatMessage` |
| D14 | 未知 provider 字段进 `ProviderState` 原样回传 | 多协议可回放；adapter 可独立升级 | 只保留中立字段 |
| D15 | adapter 单次请求，重试归 TurnWorker | 避免隐藏重试/重复输出；turn 层可观测 | 用 `SamplerActor` 重试 |
| D16 | 能力预检 + 显式降级 | 不支持的能力不会静默丢或 400 | 先发请求再看错误 |
| D17 | 依赖只允许 pin git/fork 或 vendor | 换机器可构建；可审计 | 本机 path / 跟随 main |
| D18 | BotThread 与 Session 分离 | 只读认知/社交 ≠ 写执行；避免复用状态机 | 用 Session 兼作 Bot 对话 |
| D18 | 沙箱策略按平台拆成 sandbox-{mac,linux,win} | 策略文本与平台 API 隔离；组合根按 target 引入；便于独立测试 | 在 tools 里 cfg 三份策略 |
| D19 | 目录/名称/项目进 SQLite，事件留 JSONL | 可查询、启动不扫目录；日志仍是真相源 | 全量 SQLite / 全量文件 |

---

## 23. 附录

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

`data/config.json`：

```json
{
  "bind": "127.0.0.1:8787",
  "dataDir": "./data",
  "workspace": ".",
  "agent": {
    "id": "coder",
    "version": 1,
    "systemPrompt": "...",
    "tools": ["exec_command", "write_stdin", "apply_patch", "update_plan", "view_image"],
    "approval": "on_risk"
  },
  "limits": {"maxSteps": 50, "maxToolCalls": 100, "turnTimeoutMs": 1800000, "maxOutputTokens": 8192, "maxSpawnDepth": 1},
  "security": {"sandbox": "workspace_write", "network": false, "networkAllow": [], "writableRoots": [], "unreadableGlobs": [], "maxProcesses": 0, "maxMemoryMb": 0, "cpuSeconds": 0},
  "mcp": [],
  "skills": {"roots": [], "allow": [], "maxIndexChars": 0},
  "codeMode": {"enabled": false, "tools": []},
  "a2a": {"rateLimit": 120, "rateWindowMs": 60000}
}
```

`data/models.json`（0600；密钥明文只在这里）：

```json
{
  "version": 1,
  "providers": [
    {"id": "openai", "name": "OpenAI", "api": "responses", "baseUrl": "https://api.openai.com/v1", "apiKey": "", "enabled": true,
     "models": [{"id": "gpt-5.1-codex", "contextWindow": 400000, "maxOutputTokens": 32000, "enabled": true}]}
  ],
  "defaults": {"defaultModel": {"provider": "openai", "model": "gpt-5.1-codex"}, "fastModel": null}
}
```

---

**一句话总结：Agent 是定义，Session 是执行资产，Bot 是自持的只读认知主体，Supervisor 是目录；BotThread 与 Session 是两种身份；记忆和摘要连接 Bot 与 Session；Turn 是有界契约；日志是唯一真相；token 不碰磁盘、网络和 actor mailbox。**
