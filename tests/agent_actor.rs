use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::json;
use theta::core::dispatcher::{Dispatcher, EventPublisher};
use theta::domain::agent::events::{
    ContextEvent, LLMCompleted, LLMRequest, ToolCallRequest, UserInput,
};
use theta::domain::consumer::Consumer;
use theta::domain::event::{BoxError, EventEnvelope, EventScope};
use theta::domain::id::{AgentStateId, RunId};
use theta::domain::llm::{
    AssistantMessage, Candidate, ContentBlock, ContextItem, FinishReason, ModelResponse, ToolCall,
    Usage,
};
use theta::nodes::agent_actor::AgentActor;
use theta::nodes::tool_node::ToolNode;
use theta::service::mailbox::AgentMailbox;

fn sample_tool_call(id: &str) -> ToolCall {
    ToolCall::new(id, "echo", json!({})).with_raw_arguments("{}")
}

fn response(items: Vec<ContextItem>, finish_reason: FinishReason) -> ModelResponse {
    ModelResponse {
        provider_response_id: Some("resp_test".to_string()),
        candidates: vec![Candidate {
            items,
            finish_reason,
            raw_finish_reason: None,
        }],
        usage: Usage::default(),
        replay_state: Vec::new(),
        raw: None,
    }
}

fn user_text(item: &ContextItem) -> &str {
    let ContextItem::UserMessage(message) = item else {
        panic!("expected user message");
    };
    match message.parts.as_slice() {
        [ContentBlock::Text { text, .. }] => text,
        _ => panic!("expected one text part"),
    }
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
            response(
                vec![ContextItem::ToolCall(sample_tool_call("call_1"))],
                FinishReason::ToolCalls,
            )
        } else {
            response(
                vec![ContextItem::AssistantMessage(AssistantMessage::text(
                    "done",
                ))],
                FinishReason::Stop,
            )
        };
        self.publisher
            .publish(envelope.reply(ContextEvent::LLMCompleted(LLMCompleted { response })))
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
    let dispatcher = Dispatcher::new();
    let mailbox = AgentMailbox::in_memory(dispatcher.publisher());
    let recorder = Arc::new(RequestRecorder::default());

    dispatcher.subscribe::<LLMRequest, _>(Arc::clone(&recorder));
    dispatcher.subscribe::<ContextEvent, _>(AgentActor::new(mailbox.clone()));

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
    assert_eq!(state.context.len(), 1);
    assert_eq!(user_text(&state.context[0]), "hello");

    let seen = recorder.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].scope, scope);
    assert_eq!(seen[0].correlation_id, Some(input_id));
    assert_eq!(seen[0].causation_id, Some(input_id));
}

#[tokio::test]
async fn second_input_appends_to_existing_state() {
    let dispatcher = Dispatcher::new();
    let mailbox = AgentMailbox::in_memory(dispatcher.publisher());
    let recorder = Arc::new(RequestRecorder::default());

    dispatcher.subscribe::<LLMRequest, _>(Arc::clone(&recorder));
    dispatcher.subscribe::<ContextEvent, _>(AgentActor::new(mailbox.clone()));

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
    assert_eq!(state.context.len(), 2);
    assert_eq!(user_text(&state.context[0]), "first");
    assert_eq!(user_text(&state.context[1]), "second");
    assert_eq!(recorder.seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn llm_completed_with_tool_calls_persists_item_then_publishes_request() {
    let dispatcher = Dispatcher::new();
    let mailbox = AgentMailbox::in_memory(dispatcher.publisher());
    let recorder = Arc::new(ToolRequestRecorder::default());
    let scope = EventScope::new(AgentStateId::new(), RunId::new());

    mailbox.create_state(scope.state_id).await.unwrap();

    dispatcher.subscribe::<ToolCallRequest, _>(Arc::clone(&recorder));
    dispatcher.subscribe::<ContextEvent, _>(AgentActor::new(mailbox.clone()));

    dispatcher
        .publish(EventEnvelope::new(
            scope,
            ContextEvent::LLMCompleted(LLMCompleted {
                response: response(
                    vec![ContextItem::ToolCall(sample_tool_call("call_1"))],
                    FinishReason::ToolCalls,
                ),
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
    assert_eq!(state.context.len(), 1);
    let call = state.context[0]
        .as_tool_call()
        .expect("tool call persisted");
    assert_eq!(call.call_id.as_str(), "call_1");

    let seen = recorder.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].scope, scope);
}

#[tokio::test]
async fn tool_call_loop_appends_results_before_next_llm_request() {
    let dispatcher = Dispatcher::new();
    let mailbox = AgentMailbox::in_memory(dispatcher.publisher());
    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    let actor = Arc::new(AgentActor::new(mailbox.clone()));
    let llm = Arc::new(ScriptedLlm {
        publisher: dispatcher.publisher(),
        calls: AtomicUsize::new(0),
    });

    dispatcher.subscribe::<ContextEvent, _>(Arc::clone(&actor));
    dispatcher.subscribe::<LLMRequest, _>(Arc::clone(&llm));
    dispatcher.subscribe::<ToolCallRequest, _>(ToolNode::new(dispatcher.publisher()));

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
    assert_eq!(state.context.len(), 4);
    assert!(matches!(state.context[0], ContextItem::UserMessage(_)));
    let call = state.context[1].as_tool_call().expect("tool call item");
    assert_eq!(call.call_id.as_str(), "call_1");
    let result = state.context[2].as_tool_result().expect("tool result item");
    assert_eq!(result.call_id.as_str(), "call_1");
    let ContextItem::AssistantMessage(message) = &state.context[3] else {
        panic!("expected assistant message");
    };
    assert_eq!(message.parts, vec![ContentBlock::text("done")]);
}

#[tokio::test]
async fn concurrent_agent_events_are_serialized_by_mailbox() {
    let dispatcher = Dispatcher::new();
    let mailbox = AgentMailbox::in_memory(dispatcher.publisher());
    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    let actor = Arc::new(AgentActor::new(mailbox.clone()));

    dispatcher.subscribe::<ContextEvent, _>(Arc::clone(&actor));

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
            response: response(
                vec![ContextItem::AssistantMessage(AssistantMessage::text(
                    "reply",
                ))],
                FinishReason::Stop,
            ),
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
    assert_eq!(state.context.len(), 2);
    assert!(
        state
            .context
            .iter()
            .any(|item| matches!(item, ContextItem::UserMessage(_)))
    );
    assert!(
        state
            .context
            .iter()
            .any(|item| matches!(item, ContextItem::AssistantMessage(_)))
    );
}
