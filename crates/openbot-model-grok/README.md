## 复用 grok-build 的 SamplingClient + stream_*


| 验证 | 结果 |
| --- | --- |
| OpenAI Chat Completions 文本流 | ✅ |
| Anthropic Messages 文本流 | ✅ |
| OpenAI Chat 工具调用 | ✅ |
| Anthropic Messages 工具调用 | ✅ |
| tool_call → tool_result → 最终回答 | ✅ 两种协议都通过 |

复现命令：

``` bash
cargo test --workspace
cargo run -p openbot-model-grok --example probe -- --backend openai
cargo run -p openbot-model-grok --example probe -- --backend anthropic
cargo run -p openbot-model-grok --example tool_roundtrip -- openai
cargo run -p openbot-model-grok --example tool_roundtrip -- anthropic
```