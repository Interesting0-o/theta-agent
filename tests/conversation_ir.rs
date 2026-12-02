use serde_json::json;
use theta::domain::conversation::{
    Binary, CacheControl, ChatRequest, ChatResponse, ContentPart, Message, MessageContent,
    MessageOptions, ModelId, ProviderPart, StopReason, ToolCall, ToolName, ToolResult,
    ToolResultStatus, ToolSpec, Usage,
};
use theta::infrastructure::genai::{
    ConversionError, content_from_genai, content_to_genai, request_from_genai, request_to_genai,
    response_from_genai, response_to_genai,
};

fn sample_request() -> ChatRequest {
    let call = ToolCall::new("call_1", "echo", json!({"text": "hi"}))
        .with_thought_signatures(Some(vec!["call-signature".to_string()]));
    let result = ToolResult::success(&call, "ok");
    let mut assistant = Message::assistant(MessageContent::from_parts(vec![
        ContentPart::Reasoning("thinking".to_string()),
        ContentPart::ThoughtSignature("part-signature".to_string()),
        ContentPart::ToolCall(call),
        ContentPart::Provider(ProviderPart {
            provider: Some("openai".to_string()),
            model: Some("gpt-test".to_string()),
            data: json!({"type": "custom", "value": 1}),
        }),
    ]));
    assistant.options = Some(MessageOptions {
        cache_control: Some(CacheControl::Ephemeral1h),
    });

    ChatRequest {
        system: Some("system prompt".to_string()),
        messages: vec![
            Message::user(MessageContent::from_parts(vec![
                ContentPart::Text("hello".to_string()),
                ContentPart::Binary(Binary::from_base64(
                    "image/png",
                    "abc123",
                    Some("image.png".to_string()),
                )),
            ])),
            assistant,
            Message::from(result),
        ],
        tools: vec![ToolSpec {
            name: ToolName::Custom("echo".to_string()),
            description: Some("echo input".to_string()),
            schema: Some(json!({"type": "object"})),
            custom_format: None,
            strict: Some(true),
            provider_config: Some(json!({"mode": "fast"})),
            cache_control: Some(CacheControl::Ephemeral),
            eager_input_streaming: Some(true),
        }],
        previous_response_id: Some("resp_previous".to_string()),
        store: Some(true),
    }
}

#[test]
fn request_roundtrips_through_genai_without_semantic_loss() {
    let request = sample_request();

    let encoded = request_to_genai(&request).unwrap();
    let decoded = request_from_genai(encoded);

    assert_eq!(decoded, request);
}

#[test]
fn web_search_tool_config_roundtrips() {
    let request = ChatRequest::new(vec![Message::user("search")]).with_tools(vec![ToolSpec {
        name: ToolName::WebSearch,
        description: None,
        schema: None,
        custom_format: None,
        strict: None,
        provider_config: Some(json!({
            "max_uses": 3,
            "allowed_domains": ["example.com"]
        })),
        cache_control: None,
        eager_input_streaming: None,
    }]);

    let encoded = request_to_genai(&request).unwrap();
    let decoded = request_from_genai(encoded);

    assert_eq!(decoded, request);
}

#[test]
fn response_roundtrips_through_genai_without_semantic_loss() {
    let call = ToolCall::new("call_1", "echo", json!({"text": "hi"}));
    let response = ChatResponse {
        content: MessageContent::from_parts(vec![
            ContentPart::Text("answer".to_string()),
            ContentPart::ToolCall(call),
        ]),
        reasoning_content: Some("reasoning".to_string()),
        model: Some(ModelId {
            provider: "openai".to_string(),
            model: "gpt-test".to_string(),
        }),
        provider_model: Some(ModelId {
            provider: "openai".to_string(),
            model: "gpt-test-2026".to_string(),
        }),
        stop_reason: Some(StopReason::MaxTokens("length".to_string())),
        usage: Usage {
            prompt_tokens: Some(10),
            prompt_tokens_details: None,
            completion_tokens: Some(5),
            completion_tokens_details: None,
            total_tokens: Some(15),
        },
        raw_body: Some(json!({"id": "raw"})),
        response_id: Some("resp_1".to_string()),
    };

    let encoded = response_to_genai(response.clone()).unwrap();
    let decoded = response_from_genai(encoded);

    assert_eq!(decoded, response);
}

#[test]
fn tool_result_error_status_is_not_representable_in_genai() {
    let call = ToolCall::new("call_1", "echo", json!({}));
    let result = ToolResult::failure(&call, "disk full");
    let content = MessageContent::from_tool_results(vec![result]);

    let encoded = content_to_genai(&content).unwrap();
    let decoded = content_from_genai(encoded);
    let results = decoded.tool_results();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].content, "disk full");
    assert_eq!(results[0].status, ToolResultStatus::Success);
}

#[test]
fn provider_part_with_unknown_provider_is_an_explicit_error() {
    let content = MessageContent::from_parts(vec![ContentPart::Provider(ProviderPart {
        provider: Some("unknown-provider".to_string()),
        model: Some("model".to_string()),
        data: json!({"type": "custom"}),
    })]);

    let error = content_to_genai(&content).unwrap_err();

    assert_eq!(
        error,
        ConversionError::UnknownProvider("unknown-provider".to_string())
    );
}

#[test]
fn domain_ir_has_a_stable_serde_roundtrip() {
    let request = sample_request();
    let encoded = serde_json::to_value(&request).unwrap();
    let decoded: ChatRequest = serde_json::from_value(encoded).unwrap();

    assert_eq!(decoded, request);
}
