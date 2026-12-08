use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::json;
use theta::application::agent_actor::AgentActor;
use theta::application::handlers::tool_call::ToolCallHandler;
use theta::bootstrap;
use theta::domain::conversation::{
    AssistantMessage, ChatResponse, Message, Role, StopReason, ToolCall, ToolCallBatch,
};
use theta::domain::events::agent::{
    ContextEvent, LLMCompleted, LLMFailed, LLMRequest, ToolCallFailed, ToolCallRequest, UserInput,
};
use theta::messaging::{
    AgentStateId, BoxError, Consumer, EventEnvelope, EventScope, RunId, SubscriberId,
};
use theta::runtime::{Dispatcher, EventPublisher};

fn tool_call(id: &str) -> ToolCall {
    ToolCall::new(id, "echo", json!({})).unwrap()
}

fn response(message: AssistantMessage, stop_reason: StopReason) -> ChatResponse {
    ChatResponse::new(message).with_stop_reason(stop_reason)
}

fn tool_call_response(id: &str) -> ChatResponse {
    response(
        AssistantMessage::from_tool_call(tool_call(id)),
        StopReason::ToolCall("tool_calls".to_string()),
    )
}

fn text_response(text: &str) -> ChatResponse {
    response(
        AssistantMessage::from_text(text),
        StopReason::Completed("stop".to_string()),
    )
}

fn user_text(message: &Message) -> &str {
    message.first_text().expect("expected one text part")
}

struct ScriptedLlm {
    publisher: EventPublisher,
    calls: AtomicUsize,
}

#[async_trait]
impl Consumer<LLMRequest> for ScriptedLlm {
    async fn consume(
        &self,
        _event: Arc<LLMRequest>,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        let turn = self.calls.fetch_add(1, Ordering::SeqCst);
        let response = if turn == 0 {
            tool_call_response("call_1")
        } else {
            text_response("done")
        };
        self.publisher
            .publish(envelope.reply(ContextEvent::LLMCompleted(LLMCompleted {
                response: Box::new(response),
            })))
            .await?;
        Ok(())
    }
}

#[derive(Default)]
struct ToolRequestRecorder {
    seen: Mutex<Vec<EventEnvelope>>,
}

#[async_trait]
impl Consumer<ToolCallRequest> for ToolRequestRecorder {
    async fn consume(
        &self,
        event: Arc<ToolCallRequest>,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        assert_eq!(event.calls.len(), 1);
        self.seen.lock().unwrap().push(envelope.clone());
        Ok(())
    }
}

#[derive(Default)]
struct RequestRecorder {
    seen: Mutex<Vec<EventEnvelope>>,
}

#[async_trait]
impl Consumer<LLMRequest> for RequestRecorder {
    async fn consume(
        &self,
        _event: Arc<LLMRequest>,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        self.seen.lock().unwrap().push(envelope.clone());
        Ok(())
    }
}

#[tokio::test]
async fn user_input_updates_state_and_publishes_llm_request() {
    let dispatcher = Dispatcher::default();
    let mailbox = bootstrap::in_memory_mailbox(dispatcher.publisher());
    let recorder = Arc::new(RequestRecorder::default());

    dispatcher.subscribe::<LLMRequest, _>(
        SubscriberId::new("test.recorder.llm"),
        Arc::clone(&recorder),
    );
    dispatcher.subscribe::<ContextEvent, _>(
        SubscriberId::new("test.agent_actor"),
        AgentActor::new(mailbox.clone()),
    );

    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    let input = EventEnvelope::new(
        scope,
        ContextEvent::UserInput(UserInput {
            input: "hello".to_string(),
        }),
    );
    let input_id = input.event_id;

    dispatcher.publish(input).await.unwrap();
    dispatcher.flush().await;

    let state = mailbox
        .state(scope.state_id)
        .await
        .unwrap()
        .expect("state saved");
    assert_eq!(state.context().len(), 1);
    assert_eq!(state.context()[0].role(), Role::User);
    assert_eq!(user_text(&state.context()[0]), "hello");

    let seen = recorder.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].scope, scope);
    assert_eq!(seen[0].correlation_id, Some(input_id));
    assert_eq!(seen[0].causation_id, Some(input_id));
}

#[tokio::test]
async fn second_input_appends_to_existing_state() {
    let dispatcher = Dispatcher::default();
    let mailbox = bootstrap::in_memory_mailbox(dispatcher.publisher());
    let recorder = Arc::new(RequestRecorder::default());

    dispatcher.subscribe::<LLMRequest, _>(
        SubscriberId::new("test.recorder.llm"),
        Arc::clone(&recorder),
    );
    dispatcher.subscribe::<ContextEvent, _>(
        SubscriberId::new("test.agent_actor"),
        AgentActor::new(mailbox.clone()),
    );

    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    for input in ["first", "second"] {
        dispatcher
            .publish(EventEnvelope::new(
                scope,
                ContextEvent::UserInput(UserInput {
                    input: input.to_string(),
                }),
            ))
            .await
            .unwrap();
    }
    dispatcher.flush().await;

    let state = mailbox
        .state(scope.state_id)
        .await
        .unwrap()
        .expect("state saved");
    assert_eq!(state.context().len(), 2);
    assert_eq!(user_text(&state.context()[0]), "first");
    assert_eq!(user_text(&state.context()[1]), "second");
    assert_eq!(recorder.seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn empty_llm_response_does_not_append_message_or_request_llm() {
    let dispatcher = Dispatcher::default();
    let mailbox = bootstrap::in_memory_mailbox(dispatcher.publisher());
    let recorder = Arc::new(RequestRecorder::default());
    let scope = EventScope::new(AgentStateId::new(), RunId::new());

    mailbox.create_state(scope.state_id).await.unwrap();

    dispatcher.subscribe::<LLMRequest, _>(
        SubscriberId::new("test.recorder.llm"),
        Arc::clone(&recorder),
    );
    dispatcher.subscribe::<ContextEvent, _>(
        SubscriberId::new("test.agent_actor"),
        AgentActor::new(mailbox.clone()),
    );

    dispatcher
        .publish(EventEnvelope::new(
            scope,
            ContextEvent::LLMCompleted(LLMCompleted {
                response: Box::new(ChatResponse::empty()),
            }),
        ))
        .await
        .unwrap();
    dispatcher.flush().await;

    let state = mailbox
        .state(scope.state_id)
        .await
        .unwrap()
        .expect("state saved");
    assert!(state.context().is_empty());
    assert!(recorder.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn llm_completed_with_tool_calls_persists_message_then_publishes_request() {
    let dispatcher = Dispatcher::default();
    let mailbox = bootstrap::in_memory_mailbox(dispatcher.publisher());
    let recorder = Arc::new(ToolRequestRecorder::default());
    let scope = EventScope::new(AgentStateId::new(), RunId::new());

    mailbox.create_state(scope.state_id).await.unwrap();

    dispatcher.subscribe::<ToolCallRequest, _>(
        SubscriberId::new("test.recorder.tool"),
        Arc::clone(&recorder),
    );
    dispatcher.subscribe::<ContextEvent, _>(
        SubscriberId::new("test.agent_actor"),
        AgentActor::new(mailbox.clone()),
    );

    dispatcher
        .publish(EventEnvelope::new(
            scope,
            ContextEvent::LLMCompleted(LLMCompleted {
                response: Box::new(tool_call_response("call_1")),
            }),
        ))
        .await
        .unwrap();
    dispatcher.flush().await;

    let state = mailbox
        .state(scope.state_id)
        .await
        .unwrap()
        .expect("state saved");
    assert_eq!(state.context().len(), 1);
    let calls = state.context()[0].tool_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].call_id(), "call_1");

    let seen = recorder.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].scope, scope);
}

#[tokio::test]
async fn tool_call_loop_appends_results_before_next_llm_request() {
    let dispatcher = Dispatcher::default();
    let mailbox = bootstrap::in_memory_mailbox(dispatcher.publisher());
    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    let actor = Arc::new(AgentActor::new(mailbox.clone()));
    let llm = Arc::new(ScriptedLlm {
        publisher: dispatcher.publisher(),
        calls: AtomicUsize::new(0),
    });

    dispatcher
        .subscribe::<ContextEvent, _>(SubscriberId::new("test.agent_actor"), Arc::clone(&actor));
    dispatcher.subscribe::<LLMRequest, _>(SubscriberId::new("test.llm"), Arc::clone(&llm));
    dispatcher.subscribe::<ToolCallRequest, _>(
        SubscriberId::new("test.tool_handler"),
        ToolCallHandler::new(Arc::new(dispatcher.publisher())),
    );

    dispatcher
        .publish(EventEnvelope::new(
            scope,
            ContextEvent::UserInput(UserInput {
                input: "hi".to_string(),
            }),
        ))
        .await
        .unwrap();
    dispatcher.flush().await;

    assert_eq!(llm.calls.load(Ordering::SeqCst), 2);

    let state = mailbox
        .state(scope.state_id)
        .await
        .unwrap()
        .expect("state saved");
    assert_eq!(state.context().len(), 4);
    assert_eq!(state.context()[0].role(), Role::User);
    assert_eq!(state.context()[1].tool_calls()[0].call_id(), "call_1");
    assert_eq!(state.context()[2].role(), Role::Tool);
    let tool_responses = state.context()[2].tool_results();
    assert_eq!(tool_responses.len(), 1);
    assert_eq!(tool_responses[0].call_id(), "call_1");
    assert_eq!(state.context()[3].texts(), vec!["done"]);
}

#[tokio::test]
async fn concurrent_agent_events_are_serialized_by_mailbox() {
    let dispatcher = Dispatcher::default();
    let mailbox = bootstrap::in_memory_mailbox(dispatcher.publisher());
    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    let actor = Arc::new(AgentActor::new(mailbox.clone()));

    dispatcher
        .subscribe::<ContextEvent, _>(SubscriberId::new("test.agent_actor"), Arc::clone(&actor));

    mailbox.create_state(scope.state_id).await.unwrap();

    let input = EventEnvelope::new(
        scope,
        ContextEvent::UserInput(UserInput {
            input: "hello".to_string(),
        }),
    );
    let completed = EventEnvelope::new(
        scope,
        ContextEvent::LLMCompleted(LLMCompleted {
            response: Box::new(text_response("reply")),
        }),
    );

    let (input, completed) = tokio::join!(dispatcher.publish(input), dispatcher.publish(completed));
    input.unwrap();
    completed.unwrap();
    dispatcher.flush().await;

    let state = mailbox
        .state(scope.state_id)
        .await
        .unwrap()
        .expect("state saved");
    assert_eq!(state.context().len(), 2);
    assert!(state.context().iter().any(|m| m.role() == Role::User));
    assert!(state.context().iter().any(|m| m.role() == Role::Assistant));
}

#[tokio::test]
async fn tool_failure_becomes_observation_before_next_llm_request() {
    let dispatcher = Dispatcher::default();
    let mailbox = bootstrap::in_memory_mailbox(dispatcher.publisher());
    let recorder = Arc::new(RequestRecorder::default());
    let scope = EventScope::new(AgentStateId::new(), RunId::new());

    mailbox.create_state(scope.state_id).await.unwrap();

    dispatcher.subscribe::<LLMRequest, _>(
        SubscriberId::new("test.recorder.llm"),
        Arc::clone(&recorder),
    );
    dispatcher.subscribe::<ContextEvent, _>(
        SubscriberId::new("test.agent_actor"),
        AgentActor::new(mailbox.clone()),
    );

    dispatcher
        .publish(EventEnvelope::new(
            scope,
            ContextEvent::LLMCompleted(LLMCompleted {
                response: Box::new(tool_call_response("call_1")),
            }),
        ))
        .await
        .unwrap();
    dispatcher.flush().await;

    dispatcher
        .publish(EventEnvelope::new(
            scope,
            ContextEvent::ToolCallFailed(ToolCallFailed {
                calls: ToolCallBatch::try_new(vec![tool_call("call_1")]).unwrap(),
                error: "disk full".to_string(),
            }),
        ))
        .await
        .unwrap();
    dispatcher.flush().await;

    let state = mailbox
        .state(scope.state_id)
        .await
        .unwrap()
        .expect("state saved");
    assert_eq!(state.context().len(), 2);
    assert_eq!(state.context()[1].role(), Role::Tool);
    let responses = state.context()[1].tool_results();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].call_id(), "call_1");
    assert!(responses[0].content().contains("disk full"));

    assert_eq!(recorder.seen.lock().unwrap().len(), 1);
    assert_eq!(dispatcher.stats().dead_lettered, 0);
}

#[tokio::test]
async fn llm_failure_is_received_without_mutating_or_retrying() {
    let dispatcher = Dispatcher::default();
    let mailbox = bootstrap::in_memory_mailbox(dispatcher.publisher());
    let recorder = Arc::new(RequestRecorder::default());
    let scope = EventScope::new(AgentStateId::new(), RunId::new());

    mailbox.create_state(scope.state_id).await.unwrap();

    dispatcher.subscribe::<LLMRequest, _>(
        SubscriberId::new("test.recorder.llm"),
        Arc::clone(&recorder),
    );
    dispatcher.subscribe::<ContextEvent, _>(
        SubscriberId::new("test.agent_actor"),
        AgentActor::new(mailbox.clone()),
    );

    dispatcher
        .publish(EventEnvelope::new(
            scope,
            ContextEvent::LLMFailed(LLMFailed {
                error: "model unavailable".to_string(),
            }),
        ))
        .await
        .unwrap();
    dispatcher.flush().await;

    let state = mailbox
        .state(scope.state_id)
        .await
        .unwrap()
        .expect("state saved");
    assert!(state.context().is_empty());
    assert!(recorder.seen.lock().unwrap().is_empty());
    assert_eq!(dispatcher.stats().dead_lettered, 0);
}
