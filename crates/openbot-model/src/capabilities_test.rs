use super::*;

fn caps() -> ModelCapabilities {
    ModelCapabilities {
        protocol: ModelProtocol::ChatCompletions,
        model: "test".to_string(),
        streaming: true,
        tool_calls: true,
        streaming_tool_calls: true,
        parallel_tool_calls: false,
        tool_choice_modes: ToolChoiceModes {
            auto: true,
            none: true,
            required: false,
            named: true,
        },
        freeform_tools: false,
        tool_namespaces: false,
        tool_search: false,
        reasoning: ReasoningSupport::default(),
        images: true,
        hosted_tools: HostedToolMask::default(),
        structured_output: StructuredOutputSupport::default(),
        prompt_cache: PromptCacheSupport::default(),
        multiple_system: true,
        max_context_tokens: 1000,
        max_output_tokens: 100,
    }
}

#[test]
fn tool_choice_modes_are_enforced() {
    let caps = caps();
    assert!(caps.tool_choice_modes.supports(&ToolChoice::Auto));
    assert!(caps.tool_choice_modes.supports(&ToolChoice::None));
    assert!(!caps.tool_choice_modes.supports(&ToolChoice::Required));
    assert!(caps.tool_choice_modes.supports(&ToolChoice::Function {
        name: "x".to_string()
    }));
}
