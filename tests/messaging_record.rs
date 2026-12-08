use serde_json::json;
use theta::bootstrap;
use theta::domain::conversation::{
    AssistantMessage, ChatRequest, ChatResponse, ToolCall, ToolCallBatch, ToolResult,
    ToolResultBatch,
};
use theta::domain::events::agent::{
    LLMCompleted, LLMFailed, LLMRequest, ToolCallFailed, ToolCallRequest, ToolCallResponse,
    UserInput,
};
use theta::messaging::{
    AgentStateId, CodecError, Event, EventEnvelope, EventId, EventRegistry, EventScope, RunId,
};

const USER_INPUT_KIND: &str = "theta.agent.user_input.v1";

fn registry() -> EventRegistry {
    let mut registry = EventRegistry::new();
    registry.register::<UserInput>(USER_INPUT_KIND).unwrap();
    registry
}

fn scope() -> EventScope {
    EventScope::new(AgentStateId::new(), RunId::new())
}

#[test]
fn event_envelope_roundtrips_through_event_record() {
    let registry = registry();
    let parent = AgentStateId::new();
    let request = EventEnvelope::new(
        scope().with_parent(parent),
        UserInput {
            input: "hello".to_string(),
        },
    );
    let envelope = request
        .reply(UserInput {
            input: "again".to_string(),
        })
        .with_correlation(EventId::new())
        .with_sequence(7);

    let record = envelope.to_record(&registry).unwrap();
    assert_eq!(record.kind, USER_INPUT_KIND);
    assert_eq!(record.parent_state_id, Some(parent));
    assert_eq!(record.sequence, 7);
    assert_eq!(record.payload, json!({"input": "again"}));

    let decoded = record.clone().into_envelope(&registry).unwrap();
    assert_eq!(decoded.event_id, record.event_id);
    assert_eq!(decoded.scope.state_id, record.state_id);
    assert_eq!(decoded.scope.parent_state_id, record.parent_state_id);
    assert_eq!(decoded.scope.run_id, record.run_id);
    assert_eq!(decoded.sequence, record.sequence);
    assert_eq!(
        decoded.to_record(&registry).unwrap(),
        record,
        "record roundtrip must be stable"
    );
}

#[test]
fn unknown_kind_is_rejected() {
    let registry = registry();
    let error = registry
        .decode("theta.unknown.event.v1", json!({}))
        .err()
        .expect("unknown kind must fail");
    assert!(matches!(error, CodecError::UnknownKind(kind) if kind == "theta.unknown.event.v1"));
}

#[test]
fn unregistered_event_is_rejected() {
    let registry = EventRegistry::new();
    let envelope = EventEnvelope::new(
        scope(),
        UserInput {
            input: "hello".to_string(),
        },
    );

    let error = envelope.to_record(&registry).unwrap_err();
    assert!(matches!(error, CodecError::UnknownKind(kind) if kind == USER_INPUT_KIND));
}

#[test]
fn duplicate_registration_is_rejected() {
    let mut registry = registry();
    let error = registry.register::<UserInput>(USER_INPUT_KIND).unwrap_err();
    assert!(matches!(error, CodecError::DuplicateKind(kind) if kind == USER_INPUT_KIND));
}

#[test]
fn kind_mismatch_is_rejected_at_encode_time() {
    let mut registry = EventRegistry::new();
    registry
        .register::<UserInput>("theta.test.wrong_kind.v1")
        .unwrap();
    let envelope = EventEnvelope::new(
        scope(),
        UserInput {
            input: "hello".to_string(),
        },
    );

    let error = envelope.to_record(&registry).unwrap_err();
    assert!(matches!(error, CodecError::UnknownKind(kind) if kind == USER_INPUT_KIND));
}

fn assert_roundtrip<E: Event>(registry: &EventRegistry, event: E) {
    let envelope = EventEnvelope::new(scope(), event).with_sequence(1);
    let record = envelope.to_record(registry).unwrap();
    let decoded = record.clone().into_envelope(registry).unwrap();
    assert_eq!(decoded.event_name(), record.kind);
    assert_eq!(decoded.to_record(registry).unwrap(), record);
}

#[test]
fn all_registered_events_roundtrip() {
    let registry = bootstrap::event_registry();
    let call = ToolCall::new("call_1", "echo", json!({"text": "hi"})).unwrap();
    let calls = ToolCallBatch::try_new(vec![call.clone()]).unwrap();
    let result = ToolResult::success(&call, "ok");
    let results = ToolResultBatch::try_new(vec![result]).unwrap();

    assert_roundtrip(
        &registry,
        UserInput {
            input: "hello".to_string(),
        },
    );
    assert_roundtrip(
        &registry,
        LLMRequest {
            request: ChatRequest::from_user("hi"),
        },
    );
    assert_roundtrip(
        &registry,
        LLMCompleted {
            response: Box::new(ChatResponse::new(AssistantMessage::from_text("ok"))),
        },
    );
    assert_roundtrip(
        &registry,
        LLMFailed {
            error: "boom".to_string(),
        },
    );
    assert_roundtrip(
        &registry,
        ToolCallRequest {
            calls: calls.clone(),
        },
    );
    assert_roundtrip(&registry, ToolCallResponse { results });
    assert_roundtrip(
        &registry,
        ToolCallFailed {
            calls,
            error: "boom".to_string(),
        },
    );
}
