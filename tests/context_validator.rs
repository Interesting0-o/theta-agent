use serde_json::json;
use theta::domain::agent::validator::ContextValidator;
use theta::domain::conversation::{
    AssistantMessage, AssistantPart, Message, ToolCall, ToolResult, ToolResultStatus,
};

fn tool_call(id: &str) -> Message {
    Message::assistant(AssistantMessage::new(vec![AssistantPart::ToolCall(
        ToolCall::new(id, "echo", json!({})),
    )]))
}

fn tool_response(id: &str) -> Message {
    Message::from(ToolResult::new(id, None, "ok", ToolResultStatus::Success))
}

#[test]
fn validator_accepts_complete_tool_transaction() {
    let messages = vec![
        tool_call("call_1"),
        tool_call("call_2"),
        tool_response("call_1"),
        tool_response("call_2"),
        Message::user("next"),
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
    let messages = vec![tool_call("call_1"), Message::user("next")];
    assert!(ContextValidator.validate(&messages).is_err());
}

#[test]
fn validator_rejects_new_system_input_while_call_is_pending() {
    let messages = vec![tool_call("call_1"), Message::system("next")];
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
