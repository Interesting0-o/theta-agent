use serde_json::json;
use theta::domain::conversation::{
    AssistantMessage, Binary, CacheControl, ChatRequest, ChatResponse, ConversationError, Message,
    MessageOptions, ModelId, PersistedConversation, ProviderPart, ToolCall, ToolCallBatch,
    ToolName, ToolResult, ToolResultBatch, ToolResultStatus, ToolSpec, UserMessage,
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
}

#[test]
fn empty_response_becomes_an_empty_turn() {
    let turn = ChatResponse::empty().into_turn().unwrap();

    assert!(turn.is_empty());
    assert!(!turn.requires_tool_execution());
    assert!(turn.texts().is_empty());
    assert!(turn.tool_calls().is_empty());
}

#[test]
fn assistant_message_rejects_duplicate_tool_calls() {
    let call = ToolCall::new("call_1", "echo", json!({})).unwrap();
    let error = AssistantMessage::from_tool_call(call.clone())
        .try_with_tool_call(call)
        .unwrap_err();

    assert_eq!(
        error,
        ConversationError::DuplicateToolCallId("call_1".to_string())
    );
}

#[test]
fn tool_call_batch_rejects_duplicate_ids() {
    let call = ToolCall::new("call_1", "echo", json!({})).unwrap();
    let error = ToolCallBatch::try_new(vec![call.clone(), call]).unwrap_err();

    assert_eq!(
        error,
        ConversationError::DuplicateToolCallId("call_1".to_string())
    );
}

#[test]
fn tool_result_batch_requires_one_result_per_call() {
    let call_1 = ToolCall::new("call_1", "echo", json!({})).unwrap();
    let call_2 = ToolCall::new("call_2", "echo", json!({})).unwrap();
    let calls = ToolCallBatch::try_new(vec![call_1.clone(), call_2]).unwrap();
    let error =
        ToolResultBatch::for_calls(&calls, vec![ToolResult::success(&call_1, "ok")]).unwrap_err();

    assert_eq!(
        error,
        ConversationError::ToolResultCountMismatch {
            expected: 2,
            actual: 1,
        }
    );
}

#[test]
fn tool_result_batch_rejects_unknown_result() {
    let call = ToolCall::new("call_1", "echo", json!({})).unwrap();
    let other = ToolCall::new("call_2", "echo", json!({})).unwrap();
    let calls = ToolCallBatch::try_new(vec![call]).unwrap();
    let error =
        ToolResultBatch::for_calls(&calls, vec![ToolResult::success(&other, "ok")]).unwrap_err();

    assert_eq!(
        error,
        ConversationError::MissingToolResult {
            call_id: "call_1".to_string()
        }
    );
}

#[test]
fn tool_result_batch_rejects_name_mismatch() {
    let call = ToolCall::new("call_1", "echo", json!({})).unwrap();
    let calls = ToolCallBatch::try_new(vec![call]).unwrap();
    let result = ToolResult::new(
        "call_1",
        Some("other".to_string()),
        "ok",
        ToolResultStatus::Success,
    )
    .unwrap();
    let error = ToolResultBatch::for_calls(&calls, vec![result]).unwrap_err();

    assert_eq!(
        error,
        ConversationError::ToolResultNameMismatch {
            call_id: "call_1".to_string(),
            expected: "echo".to_string(),
            actual: "other".to_string(),
        }
    );
}

#[test]
fn tool_result_batch_rejects_duplicate_ids() {
    let call = ToolCall::new("call_1", "echo", json!({})).unwrap();
    let result = ToolResult::success(&call, "ok");
    let error = ToolResultBatch::try_new(vec![result.clone(), result]).unwrap_err();

    assert_eq!(
        error,
        ConversationError::DuplicateToolResultId("call_1".to_string())
    );
}

#[test]
fn tool_message_rejects_duplicate_results() {
    let call = ToolCall::new("call_1", "echo", json!({})).unwrap();
    let result = ToolResult::success(&call, "ok");
    let error = Message::try_tool_batch(vec![result.clone(), result]).unwrap_err();

    assert_eq!(
        error,
        ConversationError::DuplicateToolResultId("call_1".to_string())
    );
}

#[test]
fn tool_spec_rejects_empty_custom_name() {
    let error = ToolSpec::try_new(ToolName::Custom("  ".to_string())).unwrap_err();

    assert_eq!(error, ConversationError::EmptyToolName);
}

#[test]
fn chat_request_rejects_duplicate_tool_names() {
    let request = ChatRequest::new(vec![Message::user("hi")]);
    let error = request
        .with_tools(vec![
            ToolSpec::try_new(ToolName::Custom("echo".to_string())).unwrap(),
            ToolSpec::try_new(ToolName::Custom("echo".to_string())).unwrap(),
        ])
        .unwrap_err();

    assert_eq!(
        error,
        ConversationError::DuplicateToolName("echo".to_string())
    );
}

#[test]
fn model_turn_carries_model_identity() {
    let response = ChatResponse::new(AssistantMessage::from_text("ok"))
        .with_model(ModelId {
            provider: "openai".to_string(),
            model: "gpt-test".to_string(),
        })
        .with_provider_model(ModelId {
            provider: "openai".to_string(),
            model: "gpt-test-2026".to_string(),
        });
    let turn = response.into_turn().unwrap();

    assert_eq!(
        turn.model().map(|model| model.model.as_str()),
        Some("gpt-test")
    );
    assert_eq!(
        turn.provider_model().map(|model| model.model.as_str()),
        Some("gpt-test-2026")
    );
}

#[test]
fn tool_result_status_variants_have_stable_names() {
    let cases = [
        (ToolResultStatus::Success, "success"),
        (ToolResultStatus::Error, "error"),
        (ToolResultStatus::Denied, "denied"),
        (ToolResultStatus::Cancelled, "cancelled"),
        (ToolResultStatus::TimedOut, "timed_out"),
        (ToolResultStatus::Unknown, "unknown"),
    ];

    for (status, expected) in cases {
        let encoded = serde_json::to_value(status).unwrap();
        assert_eq!(encoded, json!(expected));
        let decoded: ToolResultStatus = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, status);
    }
}

#[test]
fn message_json_shape_is_role_tagged_v1() {
    let call = ToolCall::new("call_1", "echo", json!({})).unwrap();
    let result = ToolResult::success(&call, "ok");
    let request = ChatRequest::new(vec![
        Message::system("be concise"),
        Message::user("hello"),
        Message::Assistant(
            AssistantMessage::from_reasoning("thinking")
                .try_with_tool_call(call)
                .unwrap(),
        ),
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

#[test]
fn user_message_exposes_binary_and_text_views() {
    let message = UserMessage::from_text("hello").with_binary(Binary::from_base64(
        "image/png",
        "abc123",
        Some("image.png".to_string()),
    ));

    assert_eq!(message.texts(), vec!["hello"]);
    assert_eq!(message.first_text(), Some("hello"));
    assert_eq!(message.binaries().len(), 1);
    assert_eq!(message.binaries()[0].content_type(), "image/png");
}

#[test]
fn assistant_message_exposes_thought_signature_view() {
    let call = ToolCall::new("call_1", "echo", json!({}))
        .unwrap()
        .with_thought_signatures(Some(vec!["call-signature".to_string()]));
    let message = AssistantMessage::from_thought_signature("part-signature")
        .try_with_tool_call(call)
        .unwrap()
        .with_reasoning("thinking");

    assert_eq!(
        message.thought_signatures(),
        vec!["part-signature", "call-signature"]
    );
    assert_eq!(message.reasoning(), Some("thinking"));
}

#[test]
fn old_weak_message_shape_is_rejected() {
    let old_shape = json!({
        "role": "user",
        "content": [{"type": "text", "value": "hello"}]
    });

    let error = serde_json::from_value::<Message>(old_shape).unwrap_err();

    assert!(error.to_string().contains("missing field `parts`"));
}

#[test]
fn empty_message_parts_are_rejected_during_deserialization() {
    let user_error = serde_json::from_value::<Message>(json!({
        "role": "user",
        "parts": []
    }))
    .unwrap_err();
    assert!(user_error.to_string().contains("has no content parts"));

    let assistant_error = serde_json::from_value::<Message>(json!({
        "role": "assistant",
        "parts": []
    }))
    .unwrap_err();
    assert!(assistant_error.to_string().contains("has no content parts"));
}

#[test]
fn empty_tool_results_are_rejected_during_deserialization() {
    let error = serde_json::from_value::<Message>(json!({
        "role": "tool",
        "results": []
    }))
    .unwrap_err();

    assert!(error.to_string().contains("tool message has no results"));
}

#[test]
fn empty_tool_results_are_rejected_by_constructors() {
    assert_eq!(
        Message::try_tool_batch(vec![]).unwrap_err(),
        ConversationError::EmptyToolResults
    );
    assert_eq!(
        AssistantMessage::try_from_tool_calls(vec![]).unwrap_err(),
        ConversationError::EmptyParts {
            role: theta::domain::conversation::Role::Assistant
        }
    );
}

#[test]
fn tool_call_and_result_reject_empty_ids() {
    assert_eq!(
        ToolCall::new("", "echo", json!({})).unwrap_err(),
        ConversationError::EmptyToolCallId
    );
    assert_eq!(
        ToolCall::new("call_1", "", json!({})).unwrap_err(),
        ConversationError::EmptyToolName
    );
    assert_eq!(
        ToolResult::new("", None, "ok", ToolResultStatus::Success).unwrap_err(),
        ConversationError::EmptyToolCallId
    );
}

#[test]
fn provider_part_requires_a_complete_model_pair() {
    let error = ProviderPart::with_model("openai", "", json!({})).unwrap_err();
    assert_eq!(error, ConversationError::IncompleteProviderModel);

    let error = serde_json::from_value::<ProviderPart>(json!({"provider": "openai", "data": {}}))
        .unwrap_err();
    assert!(error.to_string().contains("both provider and model"));
}

#[test]
fn persisted_conversation_requires_the_current_version() {
    let messages = vec![Message::user("hello")];
    let persisted = PersistedConversation::new(messages.clone());
    assert_eq!(persisted.version(), 1);

    let encoded = serde_json::to_value(&persisted).unwrap();
    assert_eq!(
        encoded,
        json!({
            "version": 1,
            "messages": [{"role": "user", "parts": [{"type": "text", "value": "hello"}]}]
        })
    );
    let decoded: PersistedConversation = serde_json::from_value(encoded).unwrap();
    assert_eq!(decoded.messages(), messages.as_slice());

    let error =
        serde_json::from_value::<PersistedConversation>(json!({"version": 99, "messages": []}))
            .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unsupported conversation IR version")
    );
}
