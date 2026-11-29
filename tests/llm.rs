use serde_json::json;
use theta::domain::id::{ItemId, ToolCallId};
use theta::domain::llm::{
    AssistantMessage, Candidate, ContentBlock, ContextItem, FinishReason, ItemMeta, ItemStatus,
    LlmError, Media, MediaSource, ModelRequest, ModelResponse, ProviderState, Reasoning, ToolCall,
    ToolChoice, ToolDefinition, ToolResult, Usage, UserMessage,
};

#[test]
fn context_items_keep_meta_and_role_specific_parts() {
    let user = ContextItem::UserMessage(UserMessage::new(vec![
        ContentBlock::text("describe"),
        ContentBlock::Image(Media::url("https://example.com/a.png")),
    ]));
    assert_eq!(user.meta().status, ItemStatus::Completed);
    assert!(matches!(user, ContextItem::UserMessage(_)));

    let assistant = ContextItem::AssistantMessage(AssistantMessage::text("ok"));
    assert!(matches!(assistant, ContextItem::AssistantMessage(_)));
}

#[test]
fn tool_call_and_result_are_independent_items_with_stable_ids() {
    let call = ToolCall::new("call_1", "echo", json!({ "text": "hi" }))
        .with_raw_arguments("{\"text\":\"hi\"}");
    let result = ToolResult::text("call_1", "hi");

    let call_id = call.call_id.clone();
    let result_id = result.call_id.clone();
    assert_eq!(call_id, ToolCallId::new("call_1"));
    assert_eq!(result_id, call_id);
    assert_eq!(call.raw_arguments.as_deref(), Some("{\"text\":\"hi\"}"));

    let items = [ContextItem::ToolCall(call), ContextItem::ToolResult(result)];
    assert!(items[0].as_tool_call().is_some());
    assert!(items[1].as_tool_result().is_some());
}

#[test]
fn request_keeps_system_and_tools_outside_context_items() {
    let request = ModelRequest {
        system: Some("be concise".to_string()),
        input: vec![ContextItem::UserMessage(UserMessage::text("hi"))],
        tools: vec![ToolDefinition {
            name: "echo".to_string(),
            description: Some("echo input".to_string()),
            parameters: json!({
                "type": "object",
                "properties": { "text": { "type": "string" } },
                "required": ["text"]
            }),
        }],
        tool_choice: ToolChoice::Required,
    };

    assert_eq!(request.system.as_deref(), Some("be concise"));
    assert_eq!(request.input.len(), 1);
    assert_eq!(request.tool_choice, ToolChoice::Required);
}

#[test]
fn response_candidates_preserve_item_order() {
    let response = ModelResponse {
        provider_response_id: Some("resp_1".to_string()),
        candidates: vec![Candidate {
            items: vec![
                ContextItem::AssistantMessage(AssistantMessage::text("before")),
                ContextItem::Reasoning(Reasoning {
                    meta: ItemMeta::completed().with_id(ItemId::new("reason_1")),
                    summary: vec!["summary".to_string()],
                    content: Some("thinking".to_string()),
                    encrypted_content: Some("encrypted".to_string()),
                }),
                ContextItem::ToolCall(ToolCall::new("call_1", "echo", json!({}))),
                ContextItem::AssistantMessage(AssistantMessage::text("after")),
            ],
            finish_reason: FinishReason::ToolCalls,
            raw_finish_reason: Some("tool_calls".to_string()),
        }],
        usage: Usage {
            input_tokens: Some(1),
            output_tokens: Some(2),
            total_tokens: Some(3),
            ..Usage::default()
        },
        replay_state: vec![ProviderState {
            provider: "test".to_string(),
            protocol: "test".to_string(),
            model: Some("test-model".to_string()),
            data: json!({ "response_id": "resp_1" }),
        }],
        raw: Some(json!({ "id": "resp_1" })),
    };

    let items = &response.candidates[0].items;
    assert!(matches!(items[0], ContextItem::AssistantMessage(_)));
    assert!(matches!(items[1], ContextItem::Reasoning(_)));
    assert!(items[2].as_tool_call().is_some());
    assert!(matches!(items[3], ContextItem::AssistantMessage(_)));
    assert_eq!(response.usage.total_tokens, Some(3));
    assert_eq!(response.replay_state.len(), 1);
    assert!(response.raw.is_some());
}

#[test]
fn media_sources_are_explicit() {
    let image = Media::base64("aGVsbG8=", "image/png");
    assert_eq!(image.mime_type.as_deref(), Some("image/png"));
    assert!(matches!(image.source, MediaSource::Base64 { .. }));

    let url = Media::url("https://example.com/a.png");
    assert!(matches!(url.source, MediaSource::Url { .. }));
}

#[test]
fn llm_error_display_keeps_category_and_detail() {
    let error = LlmError::RateLimited("retry after 2s".to_string());
    assert_eq!(
        error.to_string(),
        "llm rate limited: retry after 2s".to_string()
    );
}
