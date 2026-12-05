use serde_json::json;
use theta::domain::conversation::{
    AssistantMessage, ContextValidator, Message, SendableContext, StateInvariant, ToolCall,
    ToolResult, ToolResultStatus,
};

fn tool_call(id: &str) -> Message {
    Message::assistant(AssistantMessage::from_tool_call(
        ToolCall::new(id, "echo", json!({})).unwrap(),
    ))
}

fn tool_response(id: &str) -> Message {
    Message::from(ToolResult::new(id, None, "ok", ToolResultStatus::Success).unwrap())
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
    assert!(SendableContext.validate(&messages).is_ok());
    assert!(StateInvariant.validate(&messages).is_ok());
}

#[test]
fn validator_rejects_orphan_tool_response() {
    let messages = vec![tool_response("missing")];
    assert!(ContextValidator.validate(&messages).is_err());
    assert!(SendableContext.validate(&messages).is_err());
    assert!(StateInvariant.validate(&messages).is_err());
}

#[test]
fn validator_rejects_missing_tool_response() {
    let messages = vec![tool_call("call_1")];
    assert!(ContextValidator.validate(&messages).is_err());
    assert!(SendableContext.validate(&messages).is_err());
    assert!(StateInvariant.validate(&messages).is_ok());
}

#[test]
fn validator_rejects_new_user_input_while_call_is_pending() {
    let messages = vec![tool_call("call_1"), Message::user("next")];
    assert!(ContextValidator.validate(&messages).is_err());
    assert!(SendableContext.validate(&messages).is_err());
    assert!(StateInvariant.validate(&messages).is_err());
}

#[test]
fn validator_rejects_new_system_input_while_call_is_pending() {
    let messages = vec![tool_call("call_1"), Message::system("next")];
    assert!(ContextValidator.validate(&messages).is_err());
    assert!(SendableContext.validate(&messages).is_err());
    assert!(StateInvariant.validate(&messages).is_err());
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
    assert!(SendableContext.validate(&messages).is_err());
    assert!(StateInvariant.validate(&messages).is_err());
}

#[test]
fn state_invariant_allows_a_pending_tool_call_at_the_tail() {
    let messages = vec![
        Message::user("hi"),
        tool_call("call_1"),
        tool_call("call_2"),
        tool_response("call_1"),
    ];

    assert!(StateInvariant.validate(&messages).is_ok());
    assert!(SendableContext.validate(&messages).is_err());
}

#[test]
fn sendable_context_is_stricter_than_state_invariant() {
    let messages = vec![Message::user("hi"), tool_call("call_1")];

    assert!(StateInvariant.validate(&messages).is_ok());
    let error = SendableContext.validate(&messages).unwrap_err();
    assert!(error.to_string().contains("incomplete tool transaction"));
}
