use genai::chat::{ChatMessage, ContentPart, MessageContent, ToolCall, ToolResponse};
use serde_json::json;
use theta::domain::agent::validator::ContextValidator;

fn tool_call(id: &str) -> ChatMessage {
    ChatMessage::assistant(MessageContent::from_parts(vec![ContentPart::ToolCall(
        ToolCall {
            call_id: id.to_string(),
            fn_name: "echo".to_string(),
            fn_arguments: json!({}),
            thought_signatures: None,
        },
    )]))
}

fn tool_response(id: &str) -> ChatMessage {
    ChatMessage::from(ToolResponse::new(id, "ok"))
}

#[test]
fn validator_accepts_complete_tool_transaction() {
    let messages = vec![
        tool_call("call_1"),
        tool_call("call_2"),
        tool_response("call_1"),
        tool_response("call_2"),
        ChatMessage::user("next"),
    ];
    assert!(ContextValidator.validate(&messages).is_ok());
}

#[test]
fn validator_rejects_orphan_tool_response() {
    let messages = vec![tool_response("missing")];
    assert!(ContextValidator.validate(&messages).is_err());
}

#[test]
fn validator_rejects_missing_tool_response() {
    let messages = vec![tool_call("call_1")];
    assert!(ContextValidator.validate(&messages).is_err());
}

#[test]
fn validator_rejects_new_user_input_while_call_is_pending() {
    let messages = vec![tool_call("call_1"), ChatMessage::user("next")];
    assert!(ContextValidator.validate(&messages).is_err());
}

#[test]
fn validator_rejects_duplicate_tool_call_ids() {
    let messages = vec![
        tool_call("call_1"),
        tool_response("call_1"),
        tool_call("call_1"),
        tool_response("call_1"),
    ];
    assert!(ContextValidator.validate(&messages).is_err());
}
