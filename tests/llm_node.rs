use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use genai::ModelIden;
use genai::adapter::AdapterKind;
use genai::chat::{ChatRequest, ChatResponse, MessageContent, StopReason, Usage};
use theta::core::dispatcher::Dispatcher;
use theta::domain::agent::events::{ContextEvent, LLMRequest};
use theta::domain::consumer::Consumer;
use theta::domain::event::{BoxError, EventEnvelope, EventScope};
use theta::domain::id::{AgentStateId, RunId};
use theta::domain::llm::ChatModel;
use theta::nodes::llm_node::LLMNode;

#[derive(Default)]
struct CompletionRecorder {
    seen: Mutex<Vec<(ChatResponse, EventEnvelope)>>,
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
    requests: Mutex<Vec<ChatRequest>>,
}

#[async_trait]
impl ChatModel for FakeModel {
    async fn complete(&self, request: ChatRequest) -> genai::Result<ChatResponse> {
        self.requests.lock().unwrap().push(request);
        Ok(ChatResponse {
            content: MessageContent::from_text("hello from mock"),
            reasoning_content: None,
            model_iden: ModelIden::new(AdapterKind::OpenAI, "test-model"),
            provider_model_iden: ModelIden::new(AdapterKind::OpenAI, "test-model"),
            stop_reason: Some(StopReason::Completed("stop".to_string())),
            usage: Usage {
                prompt_tokens: Some(1),
                completion_tokens: Some(2),
                total_tokens: Some(3),
                ..Usage::default()
            },
            captured_raw_body: None,
            response_id: Some("resp_mock".to_string()),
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
            request: ChatRequest::from_user("hi"),
        },
    );
    let request_id = request.event_id;

    dispatcher.publish(request).await.unwrap();
    dispatcher.flush().await;

    let seen = recorder.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);

    let (response, envelope) = &seen[0];
    assert_eq!(response.response_id.as_deref(), Some("resp_mock"));
    assert_eq!(response.content.texts(), vec!["hello from mock"]);
    assert_eq!(response.usage.total_tokens, Some(3));

    assert_eq!(envelope.scope, scope);
    assert_eq!(envelope.correlation_id, Some(request_id));
    assert_eq!(envelope.causation_id, Some(request_id));
    assert_eq!(model.requests.lock().unwrap().len(), 1);
}
