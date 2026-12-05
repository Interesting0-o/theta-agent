use serde_json::json;
use theta::domain::agent::state::AgentState;
use theta::domain::conversation::{
    AssistantMessage, Message, PersistedConversation, Role, ToolCall, ToolResult, ToolResultStatus,
};
use theta::messaging::AgentStateId;

fn call(id: &str) -> ToolCall {
    ToolCall::new(id, "echo", json!({})).unwrap()
}

fn tool_calls(ids: &[&str]) -> Message {
    Message::assistant(
        AssistantMessage::try_from_tool_calls(ids.iter().map(|id| call(id)).collect()).unwrap(),
    )
}

#[test]
fn pending_tool_calls_are_detected_until_all_results_arrive() {
    let mut state = AgentState::new(AgentStateId::new());
    state.append_message(Message::user("hi"));
    state.append_message(tool_calls(&["call_1", "call_2"]));
    state.append_message(Message::from(ToolResult::success(&call("call_1"), "ok")));

    let pending = state.pending_tool_calls();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].call_id(), "call_2");
    assert!(state.has_pending_tool_calls());
    assert!(state.validate_state().is_ok());
    assert!(state.validate_sendable().is_err());
}

#[test]
fn unknown_results_close_pending_calls_and_restore_sendability() {
    let mut state = AgentState::new(AgentStateId::new());
    state.append_message(Message::user("hi"));
    state.append_message(tool_calls(&["call_1", "call_2"]));

    let repaired = state
        .resolve_pending_tool_calls_as_unknown("interrupted before tool result was persisted")
        .unwrap();

    assert_eq!(repaired, 2);
    assert!(!state.has_pending_tool_calls());
    assert!(state.validate_state().is_ok());
    assert!(state.validate_sendable().is_ok());

    let message = state.context().last().unwrap();
    assert_eq!(message.role(), Role::Tool);
    let results = message.tool_results();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].call_id(), "call_1");
    assert_eq!(results[0].name(), Some("echo"));
    assert_eq!(results[0].status(), ToolResultStatus::Unknown);
    assert!(
        results[0]
            .content()
            .contains("interrupted before tool result was persisted")
    );
    assert_eq!(results[1].call_id(), "call_2");
}

#[test]
fn repair_inserts_unknown_results_before_a_later_user_message() {
    let mut state = AgentState::new(AgentStateId::new());
    state.append_message(tool_calls(&["call_1"]));
    state.append_message(Message::user("next"));
    assert!(state.validate_state().is_err());

    let repaired = state
        .resolve_pending_tool_calls_as_unknown("send failed")
        .unwrap();

    assert_eq!(repaired, 1);
    assert_eq!(state.context().len(), 3);
    assert_eq!(state.context()[1].role(), Role::Tool);
    assert_eq!(state.context()[2].role(), Role::User);
    let results = state.context()[1].tool_results();
    assert_eq!(results[0].call_id(), "call_1");
    assert_eq!(results[0].status(), ToolResultStatus::Unknown);
    assert!(state.validate_state().is_ok());
    assert!(state.validate_sendable().is_ok());
}

#[test]
fn repair_without_pending_calls_is_a_no_op() {
    let mut state = AgentState::new(AgentStateId::new());
    state.append_message(Message::user("hi"));

    let repaired = state
        .resolve_pending_tool_calls_as_unknown("no-op")
        .unwrap();

    assert_eq!(repaired, 0);
    assert_eq!(state.context().len(), 1);
}

#[test]
fn repair_only_closes_calls_still_missing_results() {
    let mut state = AgentState::new(AgentStateId::new());
    state.append_message(tool_calls(&["call_1", "call_2"]));
    state.append_message(Message::from(ToolResult::success(&call("call_1"), "ok")));

    let repaired = state
        .resolve_pending_tool_calls_as_unknown("missing")
        .unwrap();

    assert_eq!(repaired, 1);
    let message = state.context().last().unwrap();
    let results = message.tool_results();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].call_id(), "call_2");
    assert_eq!(results[0].status(), ToolResultStatus::Unknown);
}

#[test]
fn state_roundtrips_through_the_persisted_conversation() {
    let state_id = AgentStateId::new();
    let mut state = AgentState::new(state_id);
    state.append_message(Message::user("hi"));
    state.append_message(tool_calls(&["call_1"]));

    let persisted = state.to_persisted();
    assert_eq!(persisted.version(), 1);
    assert_eq!(persisted.messages(), state.context());

    let encoded = serde_json::to_value(&persisted).unwrap();
    let decoded: PersistedConversation = serde_json::from_value(encoded).unwrap();
    let restored = AgentState::from_persisted(state_id, decoded);

    assert_eq!(restored.state_id(), state_id);
    assert_eq!(restored.revision(), 0);
    assert_eq!(restored.context(), state.context());
    assert!(restored.has_pending_tool_calls());
}

#[test]
fn persisted_conversation_uses_the_version_migration_entrypoint() {
    let messages = vec![Message::user("hello")];

    let persisted = PersistedConversation::from_version(1, messages.clone()).unwrap();
    assert_eq!(persisted.version(), 1);
    assert_eq!(persisted.messages(), messages.as_slice());

    let error = PersistedConversation::from_version(2, messages).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unsupported conversation IR version")
    );
}
