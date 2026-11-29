use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use theta::core::dispatcher::Dispatcher;
use theta::domain::agent::events::{ContextEvent, LLMRequest};
use theta::domain::consumer::Consumer;
use theta::domain::event::{BoxError, EventEnvelope, EventScope};
use theta::domain::id::{AgentStateId, RunId};
use theta::domain::llm::{
    AssistantMessage, Candidate, ContextItem, FinishReason, LanguageModel, LlmError, ModelRequest,
    ModelResponse, Usage, UserMessage,
};
use theta::nodes::llm_node::LLMNode;

#[derive(Default)]
struct CompletionRecorder {
    seen: Mutex<Vec<(ModelResponse, EventEnvelope)>>,
}

#[async_trait]
impl Consumer<ContextEvent> for CompletionRecorder {
    async fn consume(
        &self,
        event: Arc<ContextEvent>,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        if let ContextEvent::LLMCompleted(event) = event.as_ref() {
            self.seen
                .lock()
                .unwrap()
                .push((event.response.clone(), envelope.clone()));
        }
        Ok(())
    }
}

struct FakeModel {
    requests: Mutex<Vec<ModelRequest>>,
}

#[async_trait]
impl LanguageModel for FakeModel {
    async fn complete(&self, request: &ModelRequest) -> Result<ModelResponse, LlmError> {
        self.requests.lock().unwrap().push(request.clone());
        Ok(ModelResponse {
            provider_response_id: Some("resp_mock".to_string()),
            candidates: vec![Candidate {
                items: vec![ContextItem::AssistantMessage(AssistantMessage::text(
                    "hello from mock",
                ))],
                finish_reason: FinishReason::Stop,
                raw_finish_reason: Some("stop".to_string()),
            }],
            usage: Usage {
                input_tokens: Some(1),
                output_tokens: Some(2),
                total_tokens: Some(3),
                ..Usage::default()
            },
            replay_state: Vec::new(),
            raw: None,
        })
    }
}

#[tokio::test]
async fn llm_node_publishes_completed_event_without_history() {
    let dispatcher = Dispatcher::new();
    let recorder = Arc::new(CompletionRecorder::default());
    dispatcher.subscribe::<ContextEvent, _>(Arc::clone(&recorder));

    let model = Arc::new(FakeModel {
        requests: Mutex::new(Vec::new()),
    });
    dispatcher
        .subscribe::<LLMRequest, _>(LLMNode::with_model(dispatcher.publisher(), model.clone()));

    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    let request = EventEnvelope::new(
        scope,
        LLMRequest {
            request: ModelRequest::new(vec![ContextItem::UserMessage(UserMessage::text("hi"))]),
        },
    );
    let request_id = request.event_id;

    dispatcher.publish(request).await.unwrap();
    dispatcher.flush().await;

    let seen = recorder.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);

    let (response, envelope) = &seen[0];
    assert_eq!(response.provider_response_id.as_deref(), Some("resp_mock"));
    assert_eq!(response.candidates.len(), 1);
    assert_eq!(response.usage.total_tokens, Some(3));
    assert!(matches!(
        response.candidates[0].items[0],
        ContextItem::AssistantMessage(_)
    ));

    assert_eq!(envelope.scope, scope);
    assert_eq!(envelope.correlation_id, Some(request_id));
    assert_eq!(envelope.causation_id, Some(request_id));
    assert_eq!(model.requests.lock().unwrap().len(), 1);
}
