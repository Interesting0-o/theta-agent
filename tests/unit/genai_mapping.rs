//! genai mapping 单元测试。
//!
//! 通过 `#[path]` 从 `src/infrastructure/genai_mapping.rs` 作为 `cfg(test)` 子模块
//! 编译，因此可以访问 crate 私有的映射函数。

use genai::adapter::AdapterKind;
use genai::chat as g;
use serde_json::json;

use super::*;
use crate::domain::conversation::{
    Binary, CacheControl, MessageOptions, ModelId, ProviderPart, StopReason, ToolName, ToolSpec,
    Usage, UserMessage,
};

fn sample_request() -> ChatRequest {
    let call = ToolCall::new("call_1", "echo", json!({"text": "hi"}))
        .unwrap()
        .with_thought_signatures(Some(vec!["call-signature".to_string()]));
    let result = ToolResult::success(&call, "ok");
    let assistant = AssistantMessage::from_reasoning("thinking")
        .with_thought_signature("part-signature")
        .try_with_tool_call(call)
        .unwrap()
        .with_provider_part(
            ProviderPart::with_model("openai", "gpt-test", json!({"type": "custom", "value": 1}))
                .unwrap(),
        )
        .with_options(MessageOptions::from(CacheControl::Ephemeral1h));
    let user = UserMessage::from_text("hello").with_binary(Binary::from_base64(
        "image/png",
        "abc123",
        Some("image.png".to_string()),
    ));

    ChatRequest::new(vec![
        Message::system("system prompt"),
        Message::user_message(user),
        Message::Assistant(assistant),
        Message::from(result),
    ])
    .with_tools(vec![
        ToolSpec::try_new(ToolName::Custom("echo".to_string()))
            .unwrap()
            .with_description("echo input")
            .with_schema(json!({"type": "object"}))
            .with_strict(true)
            .with_provider_config(json!({"mode": "fast"}))
            .with_cache_control(CacheControl::Ephemeral)
            .with_eager_input_streaming(true),
    ])
    .unwrap()
    .with_previous_response_id("resp_previous")
    .with_store(true)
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
fn provider_hints_preserve_flat_json_shape() {
    let value = serde_json::to_value(sample_request()).unwrap();

    assert_eq!(value["previous_response_id"], "resp_previous");
    assert_eq!(value["store"], true);
    assert_eq!(
        value["tools"][0]["provider_config"],
        json!({"mode": "fast"})
    );
    assert_eq!(value["tools"][0]["cache_control"], "ephemeral");
    assert_eq!(value["tools"][0]["eager_input_streaming"], true);
}

#[test]
fn web_search_tool_config_roundtrips() {
    let request = ChatRequest::new(vec![Message::user("search")])
        .with_tools(vec![
            ToolSpec::try_new(ToolName::WebSearch)
                .unwrap()
                .with_provider_config(json!({
                    "max_uses": 3,
                    "allowed_domains": ["example.com"]
                })),
        ])
        .unwrap();

    let encoded = request_to_genai(&request).unwrap();
    let decoded = request_from_genai(encoded).unwrap();

    assert_eq!(decoded, request);
}

#[test]
fn response_roundtrips_through_genai_without_semantic_loss() {
    let call = ToolCall::new("call_1", "echo", json!({"text": "hi"})).unwrap();
    let response = ChatResponse::new(
        AssistantMessage::from_text("answer")
            .with_reasoning("reasoning")
            .try_with_tool_call(call)
            .unwrap(),
    )
    .with_model(ModelId {
        provider: "openai".to_string(),
        model: "gpt-test".to_string(),
    })
    .with_provider_model(ModelId {
        provider: "openai".to_string(),
        model: "gpt-test-2026".to_string(),
    })
    .with_stop_reason(StopReason::MaxTokens("length".to_string()))
    .with_usage(Usage {
        prompt_tokens: Some(10),
        prompt_tokens_details: None,
        completion_tokens: Some(5),
        completion_tokens_details: None,
        total_tokens: Some(15),
    })
    .with_raw_body(json!({"id": "raw"}))
    .with_response_id("resp_1");

    let encoded = response_to_genai(response.clone()).unwrap();
    let decoded = response_from_genai(encoded).unwrap();

    assert_eq!(decoded, response);
}

#[test]
fn tool_result_error_status_is_not_representable_in_genai() {
    let call = ToolCall::new("call_1", "echo", json!({})).unwrap();
    let result = ToolResult::failure(&call, "disk full");
    let request = ChatRequest::new(vec![Message::from(result)]);

    let decoded = request_from_genai(request_to_genai(&request).unwrap()).unwrap();
    let results = decoded.messages()[0].tool_results();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].content(), "disk full");
    assert_eq!(results[0].status(), ToolResultStatus::Success);
}

#[test]
fn provider_part_with_unknown_provider_is_an_explicit_error() {
    let request = ChatRequest::new(vec![Message::user_message(
        UserMessage::from_provider_part(
            ProviderPart::with_model("unknown-provider", "model", json!({"type": "custom"}))
                .unwrap(),
        ),
    )]);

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
fn empty_response_is_representable() {
    let response = genai_response(g::MessageContent::from_parts(vec![]), None);
    let decoded = response_from_genai(response).unwrap();

    assert!(decoded.message().is_none());
    let turn = decoded.into_turn().unwrap();
    assert!(turn.is_empty());
    assert!(!turn.requires_tool_execution());
    assert!(turn.texts().is_empty());
}

#[test]
fn response_reasoning_is_normalized_only_once() {
    let text_only = genai_response(g::MessageContent::from_text("answer"), Some("thinking"));
    let decoded = response_from_genai(text_only).unwrap();
    assert_eq!(decoded.texts(), vec!["answer"]);
    assert_eq!(
        decoded.message().and_then(AssistantMessage::reasoning),
        Some("thinking")
    );
    assert_eq!(
        serde_json::to_value(decoded.message()).unwrap(),
        json!({
            "parts": [
                {"type": "text", "value": "answer"},
                {"type": "reasoning", "value": "thinking"}
            ]
        })
    );

    let with_reasoning = genai_response(
        g::MessageContent::from_parts(vec![
            g::ContentPart::Text("answer".to_string()),
            g::ContentPart::ReasoningContent("thinking".to_string()),
        ]),
        Some("thinking"),
    );
    let decoded = response_from_genai(with_reasoning).unwrap();
    assert_eq!(decoded.texts(), vec!["answer"]);
    assert_eq!(
        decoded.message().and_then(AssistantMessage::reasoning),
        Some("thinking")
    );
    assert_eq!(
        serde_json::to_value(decoded.message()).unwrap(),
        json!({
            "parts": [
                {"type": "text", "value": "answer"},
                {"type": "reasoning", "value": "thinking"}
            ]
        })
    );
}
