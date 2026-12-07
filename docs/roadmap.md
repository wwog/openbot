# OpenBot 实现路线

> 目标架构见 [ARCHITECTURE.md](./ARCHITECTURE.md)。本文只放阶段、P0/P1、验收和开放问题，不定义最终架构。

## 0. 当前状态

协议层首轮 P0 已落地：

- `ModelItem` / `ModelResponse` / `ProviderState`
- reasoning / signature 往返
- 多 system
- Responses mock contract
- 完整 stop / usage / metrics
- 图片与 tool result 图片映射
- hosted tool 事件映射
- `Retrying` 从协议事件移除；重试归 TurnWorker
- `cargo test --workspace`：42 passed
- DeepSeek Chat / Messages 文本与 tool roundtrip 已 live 验证

仍属 P1：

- `total_timeout` 尚未在流上强制
- streaming `item_index` 尚未与最终 items 对齐
- hosted tool / 图片尚未 live smoke
- Freeform 降级诊断尚未发事件
- TurnWorker 重试、预算、turn 集成尚未开始

## 1. 里程碑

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

## 2. 协议层 P0/P1

### 2.1 P0 落地清单

| P0 | 文件 | 验收 |
|---|---|---|
| 规范会话 | `openbot-model/src/conversation.rs` | `ModelItem/ContentPart/ImageSource/ProviderState`；每个 variant 的构造/序列化/跨协议拒绝 |
| 请求/能力 | `request.rs`、`capabilities.rs`、`provider.rs` | `ModelRequest` 用 `items`；不支持的能力 preflight 失败，不触网 |
| 响应/错误/事件 | `response.rs`、`event.rs`、`error.rs` | stop/usage/metrics/cost 不丢；终态恰好一次 |
| Adapter 映射 | `openbot-model-grok/src/convert_{request,response,event}.rs` | System/Reasoning/ToolResult/Image/BackendTool 全映射 |
| 多 system | `convert_request.rs` | 2 个 system 在 Chat/Messages 都成功 |
| reasoning 往返 | `convert_request.rs` | Anthropic thinking 发出后能原样回传 |
| tool result 图片 | `convert_request.rs` | 文本 + 图片的 tool result 往返 |
| hosted tool | `convert_response.rs` / `convert_event.rs` | Responses fixture；其他协议 capability=false |
| Responses contract | `tests/responses_contract.rs` | 不依赖真实 key；事件序列 golden |
| 死代码 retry | `event.rs` / `error.rs` | 首 token 后不得静默重试 |
| Completed 细节 | `convert_response.rs` | 与 grok `ConversationResponse` 字段对账 |
| 便携性 | `Cargo.toml` / `Cargo.lock` | `cargo metadata --locked` + clean checkout |

### 2.2 P1

- `total_timeout` 流上强制
- streaming `item_index` 与最终 items 对齐
- hosted tool / 图片 live smoke
- Freeform 降级 `Diagnostic`
- 真实 provider 的 429/5xx/断流/取消混沌测试

执行顺序：

```text
1. 规范类型 + 单元测试
2. request 映射 + 多 system + tool result/images
3. response/event/error 映射 + reasoning/ProviderState
4. Responses mock contract
5. 删除 Retrying，补 emitted_output/retry_after
6. Chat/Messages live smoke + clean --locked 构建
```

## 3. 最小可运行切片

M0/M1 只做：

1. `core` 的 Turn/Event/Outcome；
2. `SessionActor + SessionWriter + TurnWorker`；
3. `openbot-model-grok` 的 Responses 后端；
4. `shell` + `apply_patch`；
5. SSE + 最小 UI；
6. 取消/审批/重连/恢复测试。

Bot、A2A、MCP、skills、code mode、远程 actor 都在之后。

## 4. 开放问题

这些不阻塞 M0/M1，但需要在对应阶段拍板：

1. **默认存储**：per-session 分段文件 vs 单 WAL（SQLite/redb）？先用接口 + 基准决定。
2. **A2A gRPC binding**：M3 只做 JSON-RPC/SSE，gRPC 是否 M5 后？
3. **多租户**：v1 是否只做单租户 + 预留字段？
4. **Code mode 信任级别**：模型生成脚本默认 in-process 还是 subprocess？
5. **Agent 升级 UX**：active session 是否允许显式升级，还是只能新 Session？
6. **远程放置**：v1 只支持显式 placement，还是自动选择？
7. **UI 技术栈**：只定事件契约，前端框架后定。
8. **Prompt 对齐粒度**：逐字复制 codex 提示词，还是按模型族重写？
