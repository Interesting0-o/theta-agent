use genai::adapter::AdapterKind;
use genai::chat as g;
use serde_json::json;
use theta::domain::conversation::{
    AssistantMessage, AssistantPart, Binary, CacheControl, ChatRequest, ChatResponse, Message,
    MessageOptions, ModelId, ProviderPart, StopReason, ToolCall, ToolName, ToolResult,
    ToolResultStatus, ToolSpec, Usage, UserPart,
};
use theta::infrastructure::genai::{
    ConversionError, message_from_genai, request_from_genai, request_to_genai, response_from_genai,
    response_to_genai,
};

fn sample_request() -> ChatRequest {
    let call = ToolCall::new("call_1", "echo", json!({"text": "hi"}))
        .with_thought_signatures(Some(vec!["call-signature".to_string()]));
    let result = ToolResult::success(&call, "ok");
    let mut assistant = AssistantMessage::new(vec![
        AssistantPart::Reasoning("thinking".to_string()),
        AssistantPart::ThoughtSignature("part-signature".to_string()),
        AssistantPart::ToolCall(call),
        AssistantPart::Provider(ProviderPart {
            provider: Some("openai".to_string()),
            model: Some("gpt-test".to_string()),
            data: json!({"type": "custom", "value": 1}),
        }),
    ]);
    assistant.options = Some(MessageOptions {
        cache_control: Some(CacheControl::Ephemeral1h),
    });

    ChatRequest {
        messages: vec![
            Message::system("system prompt"),
            Message::user_parts(vec![
                UserPart::Text("hello".to_string()),
                UserPart::Binary(Binary::from_base64(
                    "image/png",
                    "abc123",
                    Some("image.png".to_string()),
                )),
            ]),
            Message::Assistant(assistant),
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

fn genai_response(content: g::MessageContent, reasoning: Option<&str>) -> g::ChatResponse {
    let model = genai::ModelIden::new(AdapterKind::OpenAI, "test-model");
    g::ChatResponse {
        content,
        reasoning_content: reasoning.map(str::to_string),
        model_iden: model.clone(),
        provider_model_iden: model,
        stop_reason: None,
        usage: g::Usage::default(),
        captured_raw_body: None,
        response_id: None,
    }
}

#[test]
fn request_roundtrips_through_genai_without_semantic_loss() {
    let request = sample_request();

    let encoded = request_to_genai(&request).unwrap();
    let decoded = request_from_genai(encoded).unwrap();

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
    let decoded = request_from_genai(encoded).unwrap();

    assert_eq!(decoded, request);
}

#[test]
fn response_roundtrips_through_genai_without_semantic_loss() {
    let call = ToolCall::new("call_1", "echo", json!({"text": "hi"}));
    let response = ChatResponse {
        message: AssistantMessage::new(vec![
            AssistantPart::Text("answer".to_string()),
            AssistantPart::Reasoning("reasoning".to_string()),
            AssistantPart::ToolCall(call),
        ]),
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
    let decoded = response_from_genai(encoded).unwrap();

    assert_eq!(decoded, response);
}

#[test]
fn tool_result_error_status_is_not_representable_in_genai() {
    let call = ToolCall::new("call_1", "echo", json!({}));
    let result = ToolResult::failure(&call, "disk full");
    let request = ChatRequest::new(vec![Message::from(result)]);

    let decoded = request_from_genai(request_to_genai(&request).unwrap()).unwrap();
    let results = decoded.messages[0].tool_results();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].content, "disk full");
    assert_eq!(results[0].status, ToolResultStatus::Success);
}

#[test]
fn provider_part_with_unknown_provider_is_an_explicit_error() {
    let request = ChatRequest::new(vec![Message::user_parts(vec![UserPart::Provider(
        ProviderPart {
            provider: Some("unknown-provider".to_string()),
            model: Some("model".to_string()),
            data: json!({"type": "custom"}),
        },
    )])]);

    let error = request_to_genai(&request).unwrap_err();

    assert_eq!(
        error,
        ConversionError::UnknownProvider("unknown-provider".to_string())
    );
}

#[test]
fn assistant_binary_is_an_explicit_conversion_error() {
    let message = g::ChatMessage {
        role: g::ChatRole::Assistant,
        content: g::MessageContent::from_parts(vec![g::ContentPart::Binary(g::Binary {
            content_type: "image/png".to_string(),
            source: g::BinarySource::Url("https://example.com/image.png".to_string()),
            name: None,
        })]),
        options: None,
    };

    let error = message_from_genai(message).unwrap_err();

    assert_eq!(
        error,
        ConversionError::InvalidRoleContent {
            role: "assistant",
            content: "binary",
        }
    );
}

#[test]
fn response_reasoning_is_normalized_only_once() {
    let text_only = genai_response(g::MessageContent::from_text("answer"), Some("thinking"));
    let decoded = response_from_genai(text_only).unwrap();
    assert_eq!(
        decoded.message.parts,
        vec![
            AssistantPart::Text("answer".to_string()),
            AssistantPart::Reasoning("thinking".to_string()),
        ]
    );

    let with_reasoning = genai_response(
        g::MessageContent::from_parts(vec![
            g::ContentPart::Text("answer".to_string()),
            g::ContentPart::ReasoningContent("thinking".to_string()),
        ]),
        Some("thinking"),
    );
    let decoded = response_from_genai(with_reasoning).unwrap();
    assert_eq!(
        decoded.message.parts,
        vec![
            AssistantPart::Text("answer".to_string()),
            AssistantPart::Reasoning("thinking".to_string()),
        ]
    );
}

#[test]
fn message_json_shape_is_role_tagged_v1() {
    let call = ToolCall::new("call_1", "echo", json!({}));
    let result = ToolResult::success(&call, "ok");
    let request = ChatRequest::new(vec![
        Message::system("be concise"),
        Message::user("hello"),
        Message::Assistant(AssistantMessage::new(vec![
            AssistantPart::Reasoning("thinking".to_string()),
            AssistantPart::ToolCall(call),
        ])),
        Message::from(result),
    ]);

    let value = serde_json::to_value(&request).unwrap();

    assert_eq!(
        value["messages"][0],
        json!({"role": "system", "text": "be concise"})
    );
    assert_eq!(
        value["messages"][1],
        json!({"role": "user", "parts": [{"type": "text", "value": "hello"}]})
    );
    assert_eq!(
        value["messages"][2],
        json!({
            "role": "assistant",
            "parts": [
                {"type": "reasoning", "value": "thinking"},
                {"type": "tool_call", "value": {"call_id": "call_1", "name": "echo", "arguments": {}}}
            ]
        })
    );
    assert_eq!(
        value["messages"][3],
        json!({
            "role": "tool",
            "results": [
                {"call_id": "call_1", "name": "echo", "content": "ok", "status": "success"}
            ]
        })
    );
}

#[test]
fn domain_ir_has_a_stable_serde_roundtrip() {
    let request = sample_request();
    let encoded = serde_json::to_value(&request).unwrap();
    let decoded: ChatRequest = serde_json::from_value(encoded).unwrap();

    assert_eq!(decoded, request);
}
