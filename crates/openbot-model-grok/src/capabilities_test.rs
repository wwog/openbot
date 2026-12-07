use super::*;

fn config(protocol: ModelProtocol) -> ModelConfig {
    ModelConfig::new(protocol, "http://x", "k", "m")
}

#[test]
fn chat_declares_function_tools_and_native_schema() {
    let caps = capabilities(&config(ModelProtocol::ChatCompletions));
    assert!(caps.tool_calls);
    assert!(caps.structured_output.native);
    assert!(!caps.freeform_tools);
    assert!(!caps.hosted_tools.web_search);
}

#[test]
fn responses_declares_reasoning_and_hosted_tools() {
    let caps = capabilities(&config(ModelProtocol::Responses));
    assert!(caps.reasoning.replay_required);
    assert!(caps.reasoning.encrypted);
    assert!(caps.hosted_tools.web_search);
    assert!(caps.hosted_tools.x_search);
    assert!(caps.prompt_cache.key);
}

#[test]
fn capabilities_do_not_claim_conversation_layer_gaps() {
    for protocol in [
        ModelProtocol::ChatCompletions,
        ModelProtocol::Responses,
        ModelProtocol::Messages,
    ] {
        let caps = capabilities(&config(protocol));
        assert!(!caps.freeform_tools, "{protocol:?}");
        assert!(!caps.tool_namespaces, "{protocol:?}");
        assert!(!caps.tool_search, "{protocol:?}");
        assert!(!caps.hosted_tools.code_interpreter, "{protocol:?}");
        assert!(!caps.hosted_tools.tool_search, "{protocol:?}");
    }
}

#[test]
fn messages_declares_thinking_signature_and_breakpoints() {
    let caps = capabilities(&config(ModelProtocol::Messages));
    assert!(caps.reasoning.signature);
    assert!(caps.reasoning.replay_required);
    assert!(caps.structured_output.via_tool);
    assert!(caps.prompt_cache.breakpoints);
}
