mod common;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use common::{MockServer, llm_config, text_response};
use genai::chat::{ChatRequest, ChatResponse};
use theta::application::handlers::llm_request::LlmRequestHandler;
use theta::domain::events::agent::{ContextEvent, LLMRequest};
use theta::messaging::{AgentStateId, BoxError, Consumer, EventEnvelope, EventScope, RunId};
use theta::runtime::Dispatcher;
use theta::service::llm::LlmService;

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

#[tokio::test]
async fn llm_request_handler_publishes_completed_event_without_history() {
    let dispatcher = Dispatcher::default();
    let recorder = Arc::new(CompletionRecorder::default());
    dispatcher.subscribe::<ContextEvent, _>(Arc::clone(&recorder));

    let server = MockServer::start(vec![text_response("hello from mock")]);
    let llm = LlmService::with_config(llm_config(server.base_url())).unwrap();
    dispatcher.subscribe::<LLMRequest, _>(LlmRequestHandler::new(
        Arc::new(dispatcher.publisher()),
        llm,
    ));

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
    assert_eq!(response.response_id, None);
    assert_eq!(response.content.texts(), vec!["hello from mock"]);
    assert_eq!(response.usage.total_tokens, Some(3));

    assert_eq!(envelope.scope, scope);
    assert_eq!(envelope.correlation_id, Some(request_id));
    assert_eq!(envelope.causation_id, Some(request_id));

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let messages = requests[0]["messages"].as_array().expect("messages");
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[0]["content"], "hi");
}
