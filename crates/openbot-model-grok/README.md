## 复用 grok-build 的 SamplingClient + stream_*

## 验证

| 验证 | 结果 |
| --- | --- |
| OpenAI Chat Completions 文本流 | ✅ live DeepSeek |
| Anthropic Messages 文本流 | ✅ live DeepSeek |
| OpenAI Chat 工具调用 | ✅ live DeepSeek |
| Anthropic Messages 工具调用 | ✅ live DeepSeek |
| tool_call → tool_result → 最终回答 | ✅ 两种协议都通过 |
| 图片 user content | ✅ 两种协议 live 通过 |
| reasoning / 文本 `item_index` | ✅ 三种协议 mock contract |
| hosted web_search 事件与终态 items | ✅ Responses mock contract |
| 429 / 5xx / 401 / 断流 / 取消 / 总超时 | ✅ mock 混沌测试 |
| 真实流上取消 | ✅ 两种协议 live 通过 |
| hosted web_search live | ⏳ 需要支持 Responses + hosted tool 的 key |

说明：

- Freeform / Namespace 在 conversation 层没有原生形态，adapter 会降级并发
  `Diagnostic::Degraded`；能力表不会声称支持它们。
- 流式 `item_index` 是预测值；`Completed.response.items` 始终是权威。Responses 若在
  文本之后才出现 backend tool，早先 delta 的序号不会回溯。

## 复现命令

```bash
cargo test --workspace

# 文本 / 工具调用
cargo run -p openbot-model-grok --example probe -- --backend openai
cargo run -p openbot-model-grok --example probe -- --backend anthropic
cargo run -p openbot-model-grok --example tool_roundtrip -- openai
cargo run -p openbot-model-grok --example tool_roundtrip -- anthropic

# 图片（读取 .env 的 DEEPSEEK_API_KEY）
cargo run -p openbot-model-grok --example image_smoke -- openai
cargo run -p openbot-model-grok --example image_smoke -- anthropic

# 真实流取消（读取 .env 的 DEEPSEEK_API_KEY）
cargo run -p openbot-model-grok --example cancel_smoke -- openai
cargo run -p openbot-model-grok --example cancel_smoke -- anthropic

# hosted web_search（未配置 key 时跳过）
OPENBOT_HOSTED_TOOL_API_KEY=... \
OPENBOT_HOSTED_TOOL_BASE_URL=https://api.x.ai/v1 \
OPENBOT_HOSTED_TOOL_MODEL=grok-4-fast \
cargo run -p openbot-model-grok --example hosted_tool_smoke
```
