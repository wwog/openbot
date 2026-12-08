# Bot 架构（v1）

> 状态：v1 目标模型；M10.1–M10.5 已实现，Session/Thread ownership、链级 total、
> 审批策略与 durable BotThread 日志已按 2026-12-08 review 收敛。旧 `emit_decision`
> 路由仍保留为 deprecated 兼容路径，移除前它不是本规范的执行面。
>
> 与 [ARCHITECTURE.md](./ARCHITECTURE.md) 的关系：ARCHITECTURE 保留跨层不变量和
> Bot 摘要；本文展开 Bot 专属模型、协议和实现切片。两者冲突时，跨层不变量以
> ARCHITECTURE 为准，Bot 细节以本文为准。修改任一方时必须同步检查另一方。

## 0. 一句话

**Bot 是“有记忆的只读认知体 + 社会关系 + 委派能力”；Session 是“有写的执行体”；
两者之间用记忆和摘要连接，而不是用不断增长的上下文连接。**

- Bot turn：采样上下文、只读工具、可以回复/发消息/委派/记忆。
- Session turn：有写工具、持久 transcript、真正执行工作。
- BotThread：Bot 的认知/社交对话身份，不是 Session。
- 使用者：应用操作者，不在 Bot 社会图里；可读全部记忆、可停止操作。

## 1. 目标与非目标

### 1.1 目标

1. Bot 可以被创建、读取、发现、调度，并持久化。
2. Bot 有层级（level）、可见性（visibility）、域（scope），由服务端强制。
3. Bot 的 turn 只读；执行能力只存在于 Session Template。
4. Bot 之间有正式的消息/turn 协议：chat、consult、delegate。
5. Bot 拥有记忆，能在独立 turn 之间保持连续；Session 记忆可选，默认关闭。
6. 使用者可以看见全部记忆、观察线程、停止当前 turn（默认连同调度链中的 Session）。
7. Session 有 owner；Bot 拉起的 Session 与系统 Session 使用同一套执行模型，
   只多一层 owner/template 元数据。

### 1.2 非目标（v1）

- 不做 `@` mention。
- 不做多 Bot 群聊；未来作为 multi-party thread 重新设计。
- 不做 AI 自主创建 Bot；Bot 创建是业务层工作流。
- 不做 Bot 管理权限层（谁能创建/编辑 Bot 由部署层鉴权决定）。
- 不做 chain-level stop；只做 per-turn stop + 派生通知。
- 不做 `-1` 根 Bot；没有特殊 Bot 能看穿所有域。
- 不把 Bot 做成有写权限的执行体。

## 2. 角色与所有权

### 2.1 角色

| 角色 | 定义 | 不是什么 |
|---|---|---|
| **Bot** | 自持的只读认知主体：soul/rules、记忆、社会关系、委派 | 不是路由器，不是执行体 |
| **Session** | 有写的执行资产：transcript、工具、沙箱、审批 | 不是 Bot 的对话身份 |
| **使用者** | 应用的操作者/观察者 | 不是 Bot 社会图的 level/scope 节点 |

### 2.2 所有权

| 资源 | 所有者 | 生命周期 / 参与者 | 可写性 |
|---|---|---|---|
| Bot Profile | Bot 自己 | BotRegistry / Supervisor | 新版本追加，不改旧版本 |
| Bot memory | Bot 自己 | MemoryStore | Bot 单写；使用者只读 |
| BotThread 事件 | BotThreadWriter（实现为 `BotThreadLog`，每 thread 独占） | 参与者 BotActor | 单写、seq 单调 |
| Session | owner 元数据：`user/project/bot/system` | Supervisor + SessionActor | SessionWriter 单写 |
| Session transcript | SessionActor + SessionWriter | Session 生命周期 | 单写 |
| Session 审批 | owner Bot（bot-owned）或原审批通道 | SessionActor | first-wins |
| 发现卡 | Bot Profile 的投影 | BotRegistry | 随 profile 版本更新 |

**硬规则**：

- **Bot 没有 owner。** Bot 是主体，不是资产。
- **Session 有 owner，但 owner ≠ 生命周期所有者。** owner 只决定归属、记忆归属、
  审批中介和 UI 归属；Session 的创建/停止/迁移仍由 Supervisor/SessionActor 负责。
- **BotThread ≠ Session。** BotThread 是认知/社交身份；Session 是唯一执行身份。
  两者不共享 id 空间、不共享 transcript、不共享 turn 状态机。
- **使用者可读全部记忆**；这是系统可读，不是授权功能。Bot 的检索按上下文配方采样，
  发现卡是默认的跨 Bot 面。
- **只有 Supervisor 能创建/停止/迁移 Session。** Bot 只能持有 `SessionHandle`。

## 3. Bot Profile

### 3.1 字段

```text
BotProfile {
  id, version, content_hash,
  name,
  soul: SoulDocument,             // 私有，全量
  discovery: DiscoveryCard,       // 公开/按 visibility
  level: BotLevel,
  visibility: BotVisibility,
  scope: BotScope,
  agent: AgentRef,                // 委派 Session 时使用
  session_template: SessionTemplate,
  memory: BotMemoryPolicy,
  budgets: BotBudgets,
  created_at_ms, updated_at_ms
}
```

### 3.2 Soul 与发现卡

- **Soul + Rules** 是 Bot 的私有提示资产，只进入自己的系统提示词。
- **DiscoveryCard** 是 AI 从 soul/rules 生成的 **≤200 字**描述，加结构化标签：
  `name / level / visibility / scope / capabilities / status`。
- 发现卡用于其他 Bot 和使用者发现它；**不替代 soul**。行为仍由全量 soul/rules 决定。
- 发现卡随 profile 版本更新；其他 Bot 的上下文只装发现卡，不装全量 soul。
- 发现卡可以进入 BM25/向量索引；全量 soul 不离开 Bot。

### 3.3 版本与校验

- Profile 不可变；更新 = 新 `version`。已有 BotThread 固定启动时的版本，
  新 thread 使用当前版本；显式升级是后续能力。
- `content_hash` 覆盖 soul、发现卡、level、visibility、scope、agent、template、memory policy。
- 校验：id/name 非空；version ≥ 1；level 合法；visibility/scope 合法；
  discovery ≤200 字；agent 引用完整；template 工具策略是 Agent 工具策略的子集；
  memory policy 合法；budgets > 0。
- 发现卡缺失时注册失败，不静默用 soul 截断代替。

## 4. 社会模型

### 4.1 Level：权威

- 正常 level 从 `0` 开始，**数值越大权威越高**。
- 没有 `-1`，没有特殊根 Bot。
- 一个 Bot 可以向**同级或更低 level**（≤ 自己）发起。
- 可以接收**同级或更高 level**（≥ 自己）的消息。
- **回复永远允许**：收到消息的一方可回复，即使对方 level 更高。
- Level 是权威，不是智力/模型能力。

### 4.2 Visibility：发现

| 可见性 | 谁能发现它 |
|---|---|
| `public` | 所有 scope 的 Bot / 使用者 |
| `scope` | 同 scope 的 Bot / 使用者 |
| `private` | 只有自己；平台管理员可审计 |

- 默认域的 Bot 默认 `public`；私有域的 Bot 默认 `scope`。
- Bot 可以自己调高/调低；这是 Bot 的自治权。
- 使用者可以和应用里的 Bot 对话；Bot 不能主动向使用者开新话题。
- 未来的定时任务只是“被触发的 turn”，形式上主动，本质仍是触发。

### 4.3 Scope：域

- Scope 决定 Bot 属于哪个域。
- Visibility 决定谁能发现它。
- Level 决定谁能向它发起。

三者正交。**可见 ≠ 可发起**：低 level 可以看到高 level 的发现卡，但不能向它发起。

### 4.4 服务端强制

层级和可见性必须在 Supervisor/BotDirectory 层校验，不能只写在提示词里：

- `list_visible_bots(viewer)` 先按 scope/visibility 过滤，再按 level 标注可发起/不可发起。
- `send_bot_message(sender, target)` 校验 target 可见、target 的 level ≤ sender 的 level；
  target == sender 直接拒绝；否则拒绝，不创建目标 turn。
- 回复例外只对“收到消息”的同一 thread 生效，不扩大可见性。
- 使用者不是 level 节点；使用者可读全部记忆、可停止操作。

## 5. BotThread、BotMessage、BotTurn

### 5.1 BotThread

```text
BotThread {
  id: BotThreadId,               // 实现上复用 ConversationId 语义
  participants: [user | bot],
  scope,
  status: active | closed,
  created_at_ms, last_seq
}
```

- 一个 thread 是 IM 式对话：使用者↔Bot，或 Bot↔Bot。
- Thread 只存消息/turn 事件；不是 Session，不执行工具。
- 每个 thread 一个单写入点 + 单调 `seq`；事件 append-only。
- `BotThreadId` 不复用 `SessionId`；实现上可以复用现有 `ConversationId` 类型，
  但语义必须写成“BotThread”，不能叫 Session。
- Thread 是参与者共享的；每个参与者 Bot 用 `(bot_id, thread_id)` 作为自己的
  BotActor 视图。`/api/bots/{bot_id}/threads` 是参与者视图，不是 thread 所有权。
- Thread 可见性仅参与者；`scope` 记录发起方域。跨域回复只在该 thread 内有效，
  不扩大任何一方的可见性。

### 5.2 BotMessage

```text
BotMessage {
  id: BotMessageId,
  thread_id,
  sender: user | bot(BotId),
  recipient: user | bot(BotId),
  content: text | structured,
  envelope: TurnEnvelope
}

TurnEnvelope {
  root_turn_id, parent_turn_id,
  hop, depth,
  budget, deadline,
  intent: chat | consult | delegate
}
```

- 每条消息都是**接收方的一个新 BotTurn**。
- 没有共享 turn，没有两个 Bot 在同一个 turn 里同时行动。
- 发送方的 turn 在发出消息后结束；接收方的 turn 独立采样上下文。
- 消息、turn 状态、停止事件都进 thread 日志，按 `seq` 回放。

### 5.3 BotTurn

```text
BotTurn {
  id: BotTurnId,
  thread_id,
  bot_id,
  input_message_id,
  state: Queued | Sampling | ExecutingTools | Replying
       | Completed | Stopped | Failed,
  epoch,
  budget,
  created_at_ms, finished_at_ms
}
```

- BotTurn 是独立的认知 turn，不复用 Session `Turn` 的状态机/id。
- 一个 BotTurn 只读：不能写文件、不能执行命令、不能改项目。
- 一个 BotTurn 可以产生多个动作：回复使用者、给其他 Bot 发消息、委派 Session、
  写记忆；这些动作都记入 thread 日志。
- 终止条件：给出回复 / 消息已发出 / 委派被接受 / 预算耗尽 / 停止 / 错误。
- 所有等待可取消；所有重试有上限；迟到 worker 事件按 epoch 围栏丢弃。

### 5.4 Intent

| Intent | 语义 | 期望 |
|---|---|---|
| `chat` | 社交/关系对话 | 不保证回复；可以自然结束 |
| `consult` | 问一个问题 | 期望答复；答复作为新 turn 回来 |
| `delegate` | 把活交出去 | 对方可以起 Session 或继续转派；状态可追踪；结果作为消息回来 |

三种 intent 都是一等公民；不拆期实现。

### 5.5 链级限制

单 turn 短效，真正会失控的是链。控制点在链，字段在 `BotBudgets`：

- `max_chain_hops`：最大 hop/depth；
- `max_chain_turns`：整条链的 turn 总数；
- `max_chain_fanout`：整条链的消息总数；
- `max_fanout_per_turn`：单个 turn 最多发几条 Bot 消息；
- `max_chain_cost`：成本单位上限（当前每个 Bot turn 记 1）；
- `chain_deadline_ms`：从根 turn 开始的链级 deadline；
- 人工 stop。

实现方式：

- `ChainEnvelope` 随 Bot-to-bot 消息传播，携带 root/parent/hop/turns/fanout/cost/deadline/intent；
- 发送前由 `ChainLedger` 按 `root_turn_id` 单点分配 turns/fanout/cost；兄弟消息共享同一 total，
  不能从父信封各自 `+1`（否则扇出会绕过上限）；
- 预算取首次分配的快照，后续 hop 不能放宽；接收方 actor/ingest 仍按自己的 budgets `validate` 一次；
- 超限直接拒绝，不创建目标 turn；HTTP 映射为 400 `bot chain limit`；
- stop 时向已派生的 Bot turn 发送 `parent_stopped` 通知，**不自动取消**；
- 链级限制由系统强制，不依赖模型自觉。

## 6. Bot Turn 执行

### 6.1 上下文配方（采样，不累积）

| 槽位 | 默认内容 | 说明 |
|---|---|---|
| 自己 | 全量 soul + rules | 私有，不对外 |
| 当前 turn | 消息 + envelope | thread/parent/hop/budget/intent |
| 最近对话 | 当前 thread 最近 10–20 条 | 采样，不累积 |
| 可见 Bot | DiscoveryCard（200 字 + 标签） | 不装别人的全量 soul |
| 最近 Session | 最近 3 个自有 Session + 摘要 | 即使过新鲜度阈值也给摘要 |
| 可续聊 Session | freshness ≤ 阈值 | 过阈值不续聊 |
| 项目 | 系统添加的项目目录 | 元数据；详情按需 |
| 记忆 | top-K 相关事实 | scope/可见性过滤 + 混合检索 |
| 搜索 | BM25 / 向量命中 | 自动 + 工具显式触发 |
| 工具 | 只读工具 + Session Template | 插件在模板里 |

- 总 token 预算固定；超预算按顺序丢弃：搜索命中 → 项目详情 → 发现卡 →
  旧对话 → 低分记忆。soul/rules、当前消息、turn envelope 永不丢。
- 上下文每次重建；不把上一条 Bot 消息的推理直接继承。
- 连续性感来自记忆、摘要和发现卡，而不是 transcript 增长。

### 6.2 只读工具面

| 类别 | 工具 | 说明 |
|---|---|---|
| 发现 | `bot_search`、`bot_get` | 按 scope/visibility 过滤 |
| Session | `session_search`、`session_summary` | 只读；自有/可见 |
| 记忆 | `memory_search`、`remember` | `remember` 写自己的 scope |
| 项目 | `project_list`、`project_read` | 只读元数据/摘要 |
| 回复 | `reply` | 给使用者/当前 thread |
| 沟通 | `send_bot_message` | chat/consult/delegate；校验 level/visibility |
| 委派 | `dispatch_session`、`ensure_session` | 通过 SessionTemplate 拉起/复用 Session |
| 审批 | `resolve_session_approval` | 只对自有 Session，受 template policy 约束 |

明确禁止：写文件、执行命令、改项目、改 sandbox、改其他 Bot 的记忆。
这里的“只读”指不写工作区、不执行命令；`reply`/`send_bot_message`/`dispatch_session`/
`resolve_session_approval` 是控制面动作，不是工作区写。
工具参数和 schema 需要 golden 测试；新增写能力必须走 Session。

### 6.3 记忆写入

- Bot turn 结束：**总是**提取候选（显式 remember、偏好、承诺、关系变化、决策理由）。
- Session turn 结束：**可配置，默认关闭**；transcript 永远保留。
- Session 归档：可选摘要，默认关闭。
- 候选进统一 consolidation：去重、冲突裁决、scope/ownership、durable/ephemeral。
- 记忆失败不拖垮 turn；turn 以 thread 日志为准，记忆可回填。

### 6.4 停止

**停止是操作，不是权限。**

- 作用域：单个 BotTurn，不是整条链。
- 使用者/操作者可以停当前 BotTurn；平台管理员可以停任意 turn。
- `stop` 参数：`stop_derived_sessions`，默认 `true`。
  - `true`：停当前 turn，并停调度链中已拉起的 Session。
  - `false`：只停当前 turn；派生 Session 收到 `parent_stopped`，自行决定继续/停止。
- Bot-to-bot 子 turn：默认只收到 `parent_stopped` 通知，不自动取消。
- 停止是普通协议事件，不是后台管理命令：`turn.stop_requested` / `turn.stopped`
  按 thread `seq` 追加，可回放。
- IM 视图显示 `stopped` 状态；派生分支显示“上游已停止”；thread 仍可读。

## 7. 记忆

### 7.1 分层

| 层 | 内容 | 默认 | 归属 |
|---|---|---|---|
| Bot 记忆 | 事实、偏好、承诺、关系、决策理由 | 开 | Bot 自己 |
| Thread 事件 | 消息、turn 状态、停止事件 | 总是 | BotThread |
| Session 记忆 | 从 Session turn/归档提取的事实/摘要 | 关 | Session owner |
| Session transcript | 完整执行记录 | 总是 | Session |
| 全局记忆 | 部署级共享事实 | 按配置 | 系统 |

### 7.2 可见性

- **使用者可读全部记忆**（同一部署内）；这是系统可读，不做权限分层。
- Bot 的检索按自己的上下文配方采样；它可以检索自己的记忆和共享记忆。
  这不是“互读权限”，而是注意力/发现策略；发现卡是默认的跨 Bot 面。
- Session 记忆归属 Session owner；Bot 读取可见 Session 后，只能写“我看过 X”的
  引用记忆，不能把 Session 的记忆直接改写成 Bot 自己的事实。

### 7.3 检索

- 混合检索：BM25 + 向量。BM25 负责精确名字/ID/代码；向量负责语义改写/跨语言。
- **先按 scope/可见性/所有权过滤，再排序**。不是保密需要，而是相关性和越权防护。
- 记忆和摘要做 embedding；原始消息按需。不要把所有东西都向量化。
- 检索有 token 预算；超预算先压缩摘要，再裁低分记忆。

### 7.4 新鲜度与压缩

- Session freshness 是可配置评分：消息数/token 占用/年龄/摘要质量。
- token 占用是粗略淘汰信号；完整压缩成熟后可改成“可续接性”判断，甚至取消硬阈值。
- 超过阈值的 Session 不作为续聊候选，但摘要仍可参考；最近 3 个自有 Session
  永远给摘要。
- Bot 可以用摘要开一个新 Session 接着做（Session handoff）。

## 8. Session 归属、Template 与审批

### 8.1 一种 Session

- Bot 拉起的 Session 和系统 Session 是**同一种 Session**，共享生命周期、transcript、
  工具、沙箱、审批、取消、事件。
- 区别只有元数据：`owner`、`launched_by`、`template`、`scope`、`visibility`。
- owner：`user / project / bot / system`。
- UI 按 owner 过滤：Session tab 看 user/project；Bot tab 看 bot 的活动/委派。

### 8.2 Session Template

```text
SessionTemplate {
  workspace: PathBuf,
  plugins: [tool name],           // 必须是 base Agent tools 的子集
  sandbox: SecurityProfile,
  approval: ApprovalPolicy,
  budgets: AgentLimits
}
```

- 插件是 Session 级的，不是 Bot turn 级的。
- Bot 拉起 Session 时，用 `BotProfile.agent` 作为 base AgentSpec，派生一个
  `bot_template_{bot_id}` 的 AgentSpec：复制 model/prompt/tools/mcp/skills/code_mode，
  覆盖 approval/sandbox/limits，并把 template.plugins 加入 tools.allow（先校验子集）。
- 派生 Agent 通过 Supervisor `RegisterAgent` 注册；Session 使用它的 `AgentRef`。
- 没有模板外插件；不能借 Bot 绕过 base Agent 的工具策略。
- Bot 的“自己的插件”= 它默认使用的 Session Template。

### 8.3 派发

- `dispatch_session`：向已有/指定 Session 入队；校验 owner/可见性。
- `ensure_session`：用稳定 `client_key` 创建/复用；写 owner=bot、launched_by、
  template、scope、visibility。
- 派发保留 `trace_id` 和 `parent_turn_id`；不重新生成。
- Bot 不等待 Session 完成；Session 结果通过事件/摘要回到 Bot 的后续 turn。

### 8.4 审批中介

```text
Session tool call → ApprovalRequested
  → owner Bot（bot-owned Session）
      ├─ Bot context 注入 pending approvals
      ├─ session_approvals 工具读取 approval id/risk
      ├─ resolve_session_approval：
      │    ├─ deny：任何 owned approval
      │    └─ approve：Low risk 且在 template policy 内（user input 需 reason）
      └─ 更高风险：返回错误，走原有 user/project 审批通道
```

- 使用者看到的是 Bot 的解释和决定，不是原始 Session 审批卡。
- Bot 的审批决定必须可审计；使用者可随时 stop。
- `user/project` 拥有的 Session 保持原有审批通道，不经过 Bot。
- Bot 不能批准 Medium/High risk；这些必须由使用者通过原有审批入口处理。
- approve 还必须在 `SessionTemplate.approval` 内：`Never` 只能处理 `request_user_input`，
  `PerTool` 只能处理清单内工具；超出策略必须通过回复问使用者。
- `request_user_input` 是沟通通道，不是权限授予；approve 必须带 `reason`（用户回答）。
- Session owner 是类型化 `SessionOwner`；Bot 派发写 `SessionOwner::Bot`，
  项目会话写 `SessionOwner::Project`，其余默认 `User`。

### 8.5 停止与派生

- 默认 `stop_derived_sessions=true`：停当前 turn，并停它派生的 Session。
- 设为 `false`：只停当前 turn；派生 Session 收到 `parent_stopped`，自行决定继续/停止。
- Bot-to-bot 子 turn 默认只收到 `parent_stopped` 通知，不自动取消。
- Session 被停时走原有 cancel 语义；Bot 的 thread 记录 `SessionStopped`。

## 9. 存储与事件

### 9.1 存储划分

| 数据 | 存储 | 理由 |
|---|---|---|
| Bot Profile | SQLite `bots` | 目录/查询数据 |
| BotThread 索引 | SQLite `bot_threads` | 列表/过滤/最近 |
| BotThread 事件 | JSONL `data/bot_threads/{thread_id}/events.jsonl` | append-only 真相源 |
| Bot 记忆 | 按 scope 分目录的 `data/memory/{bots,projects,...}/facts.jsonl` + `MEMORY.md`/`memory_summary.md` | 现有 MemoryStore |
| Session 目录 | SQLite `sessions` + owner 列 | 现有目录 |
| Session 事件 | JSONL `data/sessions/{id}/events.jsonl` | 现有 |

事件体不进 SQLite；SQLite 只存目录/索引/摘要。

### 9.2 BotThread 事件

```text
BotThreadEvent {
  v, thread_id, seq,
  turn_id?, parent_turn_id?,
  sender, recipient,
  kind, payload, ts
}
```

Durable 事件：

- `ThreadStarted`、`MessageAppended`、`TurnQueued`、`TurnStarted`、
  `BotAction`（reply/message/dispatch/remember）、`TurnCompleted`、`TurnFailed`、
  `TurnStopped`、`SessionStopped`、`ParentStopped`、`ChainLimitReached`。

Ephemeral 事件：

- `ThinkingDelta`、`ToolProgress`、`StatusText`。

规则：

- 每个 thread 一个单写入点（BotThreadWriter，实现为 `BotThreadLog`）+ 单调 `seq`；`(thread_id, seq)` 唯一。
- seq 由 SQLite `bot_threads.last_seq` 原子分配；同一 per-thread 写锁内完成 append+fsync，
  并发写不会乱序。
- 终态只写一次；epoch 围栏。
- stop 是 durable 事件；派生通知也是 durable 事件。
- thread 事件可以回放；IM 视图是投影，不是第二套真相。
- 当前实现事件：`ThreadStarted`、`MessageAppended`、`TurnQueued`、`TurnStarted`、
  `BotAction`、`TurnCompleted`、`TurnFailed`、`TurnStopped`、`ParentStopped`、
  `ChainLimitReached`；路径 `data/bot_threads/{thread_id}/events.jsonl`。
- 回放走 `GET /api/bots/{bot_id}/threads/{thread_id}/log?after=<seq>`；SSE `Last-Event-ID`
  的日志补齐仍是后续项。

### 9.3 恢复

> 目标行为；当前只在优雅停机时由 actor 结算终态，进程崩溃后的 BotTurn 恢复尚未实现。

- 启动时按 `bot_threads` 索引恢复未关闭 thread。
- 未完成的 BotTurn 写 `TurnStopped{reason=Interrupted}`，不自动重发。
- 已派发的 Session 不因 Bot 重启自动取消；thread 里记录其状态。
- Bot Profile 从 SQLite 加载；缺失版本时 thread 标记 degraded，不静默升级。

## 10. API 与 UI

### 10.1 HTTP（概念）

| 方法/路径 | 作用 |
|---|---|
| `POST /api/bots` | 创建 Bot Profile |
| `GET /api/bots` | 列表；按 level/visibility/scope 过滤 |
| `GET /api/bots/{bot_id}` | 读取 profile |
| `GET /api/bots/{bot_id}/card` | 发现卡 |
| `GET /api/bots/{bot_id}/threads` | 线程列表 |
| `POST /api/bots/{bot_id}/threads` | 打开使用者↔Bot 线程 |
| `GET /api/bots/{bot_id}/threads/{thread_id}/messages` | 消息 |
| `POST .../messages` | 发消息；返回 Accepted |
| `GET .../events` | SSE；`id=seq`、`Last-Event-ID`（日志补齐为后续项） |
| `GET .../log?after=seq` | durable 事件回放；`seq` 单调 |
| `POST .../stop` | 停当前 BotTurn；参数 `stop_derived_sessions` |
| `GET /api/bots/{bot_id}/memory` | 使用者读记忆 |
| `GET /api/bots/{bot_id}/sessions` | Bot 拥有的 Session 活动 |

旧 `/api/bots/{conversation}/...` 路由保留为 deprecated 兼容路径，M10 后移除。

### 10.2 UI

- **Bot tab**：Bot 列表、创建、详情（soul 摘要/发现卡/level/visibility/scope）、
  对话、thread 时间线、停止、记忆、Session 活动。
- **Session tab**：user/project 的 Session；Bot 拥有的 Session 默认不混入。
- 线程视图类似 IM：消息、turn 状态、stop 按钮、派生分支“上游已停止”。
- 没有 `@`；想直接找另一个 Bot，打开对应 Bot 的 thread。

## 11. 安全与权限

### 11.1 信任边界

| 边界 | 风险 | 控制 |
|---|---|---|
| 使用者 → Bot | 越权读取/注入 | 只读工具、scope/visibility、审计 |
| Bot → Bot | 越级/越域发起 | 服务端 level/visibility 校验 |
| Bot → Session | 借委派绕过写权限 | SessionTemplate 子集、审批中介 |
| Session → 工具 | 任意命令/路径 | 现有 sandbox/审批，不放宽 |
| 记忆 → 使用者 | 可见性 | 使用者可读；Bot 检索按上下文采样 |
| 发现卡 → 其他 Bot | 信息泄漏 | 只传 ≤200 字卡，不传 soul |

### 11.2 只读边界

- Bot turn 的工具集是白名单；写/exec 工具不在 Bot 的 ToolRegistry 里。
- Bot 不能通过 plugin、MCP、code mode 获得写能力；这些只在 Session Template 里。
- Bot 的 `remember` 只写自己的记忆 scope；不能写其他 Bot/Session 的记忆。

### 11.3 审批中介

- Session 审批的 owner 是 Bot；Bot 只能在 template policy 内批准。
- 超出 policy 的提权必须问使用者；使用者回答通过新的 BotTurn 回来。
- 审批决定、参数摘要、风险、超时都进 thread 审计。
- `user/project` Session 的原审批路径不变。

### 11.4 层级与可见性

- Supervisor/BotDirectory 是唯一校验点；Gateway 不重复实现规则。
- `send_bot_message` 校验：target 可见 + target.level ≤ sender.level + 同 thread/回复例外。
- `list_visible_bots` 返回过滤后的发现卡；不返回不可见 Bot 的 id/存在性。
- 失败返回稳定错误码：`bot_not_visible`、`bot_level_denied`、`thread_closed`。

## 12. 实现地图

```text
crates/openbot-core/src/bot.rs
  BotProfile, BotVisibility, BotLevel, BotScope, BotCard, DiscoveryCard,
  BotRecord, SessionTemplate, BotMemoryPolicy, BotBudgets
crates/openbot-core/src/ids.rs
  BotTurnId

crates/openbot-store/src/bot_registry.rs
  BotRegistry trait + memory/SQLite 实现
crates/openbot-store/src/sqlite.rs
  schema v2: bots / bot_threads（last_seq 原子分配）
crates/openbot-store/src/bot_thread.rs
  BotThreadStore：参与者/ensure/close/next_seq + memory/SQLite 实现
crates/openbot-store/src/bot_thread_log.rs
  BotThreadLog：JSONL append+fsync、after/recent 回放 + memory 实现

crates/openbot-core/src/bot_thread_event.rs
  BotThreadEvent/EventKind schema v1（ThreadStarted/MessageAppended/Turn*/BotAction/...）

crates/openbot-actors/src/bot/profile/
  actor.rs        (bot_id, thread_id) mailbox / 调度 / stop / parent_stopped
  worker.rs       BotTurn 执行（只读工具循环）
  context.rs      soul/发现卡/记忆/最近 Session/pending approvals 的采样
  tools.rs        bot_search/session_search/remember/dispatch_session/
                  send_bot_message/session_approvals/resolve_session_approval
  chain.rs        ChainEnvelope / BotIntent / hops-turns-fanout-cost-deadline
  messages.rs     Ingest/Stop/Derived/WorkerDone/ParentStopped
  bus.rs          ProfileBotEvent

crates/openbot-actors/src/supervisor*.rs
  EnsureProfileBot、ProfileBotActor 缓存、SupervisorBotMessenger、
  SupervisorBotServices（cancel/query/resolve/list_owned/agent spec/register）、
  SessionOwner、SessionTemplate 派生 Agent 注册

crates/openbot-gateway/src/routes/bots.rs
  Bot CRUD/列表/读取/发现卡/记忆
crates/openbot-gateway/src/routes/bot_threads.rs
  线程消息/SSE/stop
packages/app + packages/ui
  默认 UI（React 应用层 + 组件/Story）：路由栈、会话/消息/审批展示
apps/desktop
  Electron 外壳（窗口/生命周期/IPC 转发），加载 packages/app 产物

crates/openbot-server/src/providers.rs
  默认 BotProfile 构造/播种；SessionTemplate 派生 Agent 在 actors/bot/profile/tools.rs 装配
```

## 13. 实现切片

| 切片 | 交付 | 退出条件 |
|---|---|---|
| M10.0 ✅ | 本文 + ARCHITECTURE 摘要 + roadmap | 文档交叉一致；旧 Bot 表述清理 |
| M10.1 ✅ | Profile/Registry/SQLite v2/CRUD/发现卡/层级可见性 | 创建→重启→读取；409 冲突；过滤正确 |
| M10.2 ✅ | BotTurn 调度/只读工具/记忆/stop | 脚本模型跑通；只读边界；stop 生效；p99 不退化 |
| M10.3 ✅ | Bot-to-bot/链级限制/发现搜索 | level/visibility 强制；链上限；parent_stopped |
| M10.4 ✅ | Session owner/template/审批中介 | owner 持久化；审批链路；原审批不回归 |
| M10.5 ✅ | Gateway/UI/e2e | 创建/读取/对话/停止/层级可见性 |

## 14. 开放问题

1. **向量后端**：用哪个 embedding/索引依赖？需要单独风险检查；先做可插拔接口 +
   测试用确定性 embedding。
2. **Profile 升级**：active BotThread 是否允许显式升级，还是只能新 thread？
   当前默认固定版本。
3. **群聊**：未来 multi-party thread 的 turn ownership/ordering 需要重新设计。
4. **定时任务**：未来作为“被触发的 turn”，仍属于 reply-only 语义。
5. **多租户记忆可读性**：v1 单部署内“使用者可读全部记忆”；多租户需要 tenant 过滤。
6. **Bot 管理鉴权**：v1 不做；部署层负责。
