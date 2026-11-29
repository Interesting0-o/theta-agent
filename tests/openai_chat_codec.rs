use async_openai::types::chat::{
    ChatCompletionMessageToolCalls, ChatCompletionRequestAssistantMessageContent,
    ChatCompletionRequestMessage, ChatCompletionRequestSystemMessageContent,
    ChatCompletionRequestToolMessageContent, ChatCompletionRequestUserMessageContent,
    CreateChatCompletionResponse,
};
use serde_json::json;
use theta::domain::llm::{
    Annotation, AssistantMessage, ContentBlock, ContextItem, FinishReason, LlmError, ModelRequest,
    Reasoning, ToolCall, ToolChoice, ToolDefinition, ToolResult, UserMessage,
};
use theta::infrastructure::llm::{OpenAiChatCodec, OpenAiChatProfile, ReasoningReplayPolicy};

#[test]
fn encode_folds_assistant_tool_calls_and_splits_tool_results() {
    let request = ModelRequest {
        system: Some("be concise".to_string()),
        input: vec![
            ContextItem::UserMessage(UserMessage::text("hi")),
            ContextItem::AssistantMessage(AssistantMessage::text("calling")),
            ContextItem::ToolCall(
                ToolCall::new("call_1", "echo", json!({ "text": "a" }))
                    .with_raw_arguments("{\"text\":\"a\"}"),
            ),
            ContextItem::ToolCall(ToolCall::new("call_2", "echo", json!({ "text": "b" }))),
            ContextItem::ToolResult(ToolResult::text("call_1", "a")),
            ContextItem::ToolResult(ToolResult::text("call_2", "b")),
        ],
        tools: vec![ToolDefinition {
            name: "echo".to_string(),
            description: Some("echo input".to_string()),
            parameters: json!({ "type": "object" }),
        }],
        tool_choice: ToolChoice::Auto,
    };

    let codec = OpenAiChatCodec::new();
    let encoded = codec.encode_request("test-model", &request).unwrap();
    let wire = encoded.wire;

    assert_eq!(wire.model, "test-model");
    assert_eq!(wire.messages.len(), 5);
    assert!(wire.tools.as_ref().is_some_and(|tools| tools.len() == 1));

    match &wire.messages[0] {
        ChatCompletionRequestMessage::System(message) => match &message.content {
            ChatCompletionRequestSystemMessageContent::Text(text) => {
                assert_eq!(text, "be concise");
            }
            other => panic!("unexpected system content: {other:?}"),
        },
        other => panic!("unexpected first message: {other:?}"),
    }

    match &wire.messages[1] {
        ChatCompletionRequestMessage::User(message) => match &message.content {
            ChatCompletionRequestUserMessageContent::Text(text) => assert_eq!(text, "hi"),
            other => panic!("unexpected user content: {other:?}"),
        },
        other => panic!("unexpected user message: {other:?}"),
    }

    match &wire.messages[2] {
        ChatCompletionRequestMessage::Assistant(message) => {
            match &message.content {
                Some(ChatCompletionRequestAssistantMessageContent::Text(text)) => {
                    assert_eq!(text, "calling");
                }
                other => panic!("unexpected assistant content: {other:?}"),
            }
            let tool_calls = message.tool_calls.as_ref().expect("tool calls");
            assert_eq!(tool_calls.len(), 2);
            let ChatCompletionMessageToolCalls::Function(call) = &tool_calls[0] else {
                panic!("expected function call");
            };
            assert_eq!(call.id, "call_1");
            assert_eq!(call.function.name, "echo");
            assert_eq!(call.function.arguments, "{\"text\":\"a\"}");
        }
        other => panic!("unexpected assistant message: {other:?}"),
    }

    for (index, expected_id, expected_content) in [(3, "call_1", "a"), (4, "call_2", "b")] {
        match &wire.messages[index] {
            ChatCompletionRequestMessage::Tool(message) => {
                assert_eq!(message.tool_call_id, expected_id);
                match &message.content {
                    ChatCompletionRequestToolMessageContent::Text(text) => {
                        assert_eq!(text, expected_content);
                    }
                    other => panic!("unexpected tool content: {other:?}"),
                }
            }
            other => panic!("unexpected tool message: {other:?}"),
        }
    }
}

#[test]
fn decode_preserves_text_tool_calls_usage_and_raw() {
    let fixture = json!({
        "id": "chatcmpl_1",
        "object": "chat.completion",
        "created": 1,
        "model": "test-model",
        "choices": [{
            "index": 0,
            "message": {
                "role": "assistant",
                "content": "before",
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {
                        "name": "echo",
                        "arguments": "{\"text\":\"hi\"}"
                    }
                }]
            },
            "finish_reason": "tool_calls"
        }],
        "usage": {
            "prompt_tokens": 10,
            "completion_tokens": 5,
            "total_tokens": 15,
            "prompt_tokens_details": { "cached_tokens": 2 },
            "completion_tokens_details": { "reasoning_tokens": 1 }
        }
    });
    let wire: CreateChatCompletionResponse = serde_json::from_value(fixture).unwrap();

    let codec = OpenAiChatCodec::new();
    let response = codec.decode_response(wire).unwrap();

    assert_eq!(response.provider_response_id.as_deref(), Some("chatcmpl_1"));
    assert_eq!(response.candidates.len(), 1);
    assert_eq!(
        response.candidates[0].finish_reason,
        FinishReason::ToolCalls
    );
    assert_eq!(response.usage.input_tokens, Some(10));
    assert_eq!(response.usage.output_tokens, Some(5));
    assert_eq!(response.usage.total_tokens, Some(15));
    assert_eq!(response.usage.cached_input_tokens, Some(2));
    assert_eq!(response.usage.reasoning_tokens, Some(1));
    assert_eq!(response.replay_state.len(), 1);
    assert!(response.raw.is_some());

    let items = &response.candidates[0].items;
    assert_eq!(items.len(), 2);
    let ContextItem::AssistantMessage(message) = &items[0] else {
        panic!("expected assistant message");
    };
    assert_eq!(
        message.parts,
        vec![theta::domain::llm::ContentBlock::text("before")]
    );

    let call = items[1].as_tool_call().expect("tool call item");
    assert_eq!(call.call_id.as_str(), "call_1");
    assert_eq!(call.name, "echo");
    assert_eq!(call.arguments, json!({ "text": "hi" }));
    assert_eq!(call.raw_arguments.as_deref(), Some("{\"text\":\"hi\"}"));
}

#[test]
fn encode_rejects_orphan_tool_result() {
    let request = ModelRequest::new(vec![ContextItem::ToolResult(ToolResult::text(
        "missing", "x",
    ))]);
    let codec = OpenAiChatCodec::new();

    let error = codec.encode_request("test-model", &request).unwrap_err();
    assert!(matches!(error, LlmError::InvalidRequest(_)));
}

#[test]
fn encode_rejects_reasoning_without_provider_profile() {
    let mut reasoning = Reasoning::new();
    reasoning.content = Some("thinking".to_string());
    let request = ModelRequest::new(vec![ContextItem::Reasoning(reasoning)]);
    let codec = OpenAiChatCodec::new();

    let error = codec.encode_request("test-model", &request).unwrap_err();
    assert!(matches!(error, LlmError::Unsupported(_)));
}

#[test]
fn encode_reports_dropped_annotations_and_tool_error_flag() {
    let request = ModelRequest::new(vec![
        ContextItem::UserMessage(UserMessage::new(vec![ContentBlock::Text {
            text: "hi".to_string(),
            annotations: vec![Annotation {
                kind: "url_citation".to_string(),
                payload: json!({ "url": "https://example.com" }),
            }],
        }])),
        ContextItem::AssistantMessage(AssistantMessage::text("calling")),
        ContextItem::ToolCall(ToolCall::new("call_1", "echo", json!({}))),
        ContextItem::ToolResult(ToolResult::error("call_1", "boom")),
    ]);
    let codec = OpenAiChatCodec::new();

    let encoded = codec.encode_request("test-model", &request).unwrap();
    let codes: Vec<&str> = encoded
        .report
        .warnings
        .iter()
        .map(|warning| warning.code.as_str())
        .collect();
    assert!(codes.contains(&"openai_chat.text_annotations_dropped"));
    assert!(codes.contains(&"openai_chat.tool_result_error_flag_dropped"));
}

#[test]
fn profile_can_warn_and_drop_reasoning() {
    let profile =
        OpenAiChatProfile::default().with_reasoning_replay(ReasoningReplayPolicy::WarnAndDrop);
    let codec = OpenAiChatCodec::with_profile(profile);
    let mut reasoning = Reasoning::new();
    reasoning.content = Some("thinking".to_string());
    let request = ModelRequest::new(vec![
        ContextItem::UserMessage(UserMessage::text("hi")),
        ContextItem::Reasoning(reasoning),
    ]);

    let encoded = codec.encode_request("test-model", &request).unwrap();
    assert!(
        encoded
            .report
            .warnings
            .iter()
            .any(|warning| warning.code == "openai_chat.reasoning_dropped")
    );
}

#[test]
fn encode_rejects_incomplete_tool_transaction() {
    let request = ModelRequest::new(vec![ContextItem::ToolCall(ToolCall::new(
        "call_1",
        "echo",
        json!({}),
    ))]);
    let codec = OpenAiChatCodec::new();

    let error = codec.encode_request("test-model", &request).unwrap_err();
    assert!(matches!(error, LlmError::InvalidRequest(_)));
}

#[test]
fn encode_rejects_new_user_input_with_pending_tool_call() {
    let request = ModelRequest::new(vec![
        ContextItem::ToolCall(ToolCall::new("call_1", "echo", json!({}))),
        ContextItem::UserMessage(UserMessage::text("next")),
    ]);
    let codec = OpenAiChatCodec::new();

    let error = codec.encode_request("test-model", &request).unwrap_err();
    assert!(matches!(error, LlmError::InvalidRequest(_)));
}
