mod common;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use common::{MockServer, llm_config, text_response};
use theta::application::handlers::llm_request::LlmRequestHandler;
use theta::domain::conversation::{
    ChatRequest, ChatResponse, Message, ToolResult, ToolResultStatus,
};
use theta::domain::events::agent::{ContextEvent, LLMFailed, LLMRequest};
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
                .push((event.response.as_ref().clone(), envelope.clone()));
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
    assert_eq!(response.message.texts(), vec!["hello from mock"]);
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

#[derive(Default)]
struct FailureRecorder {
    seen: Mutex<Vec<(LLMFailed, EventEnvelope)>>,
}

#[async_trait]
impl Consumer<ContextEvent> for FailureRecorder {
    async fn consume(
        &self,
        event: Arc<ContextEvent>,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        if let ContextEvent::LLMFailed(event) = event.as_ref() {
            self.seen
                .lock()
                .unwrap()
                .push((event.clone(), envelope.clone()));
        }
        Ok(())
    }
}

#[tokio::test]
async fn llm_request_handler_publishes_failure_instead_of_dead_lettering() {
    let dispatcher = Dispatcher::default();
    let recorder = Arc::new(FailureRecorder::default());
    dispatcher.subscribe::<ContextEvent, _>(Arc::clone(&recorder));

    let llm = LlmService::with_config(llm_config("http://127.0.0.1:1/v1")).unwrap();
    dispatcher.subscribe::<LLMRequest, _>(LlmRequestHandler::new(
        Arc::new(dispatcher.publisher()),
        llm,
    ));

    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    let request = EventEnvelope::new(
        scope,
        LLMRequest {
            request: ChatRequest::new(vec![Message::from(ToolResult::new(
                "missing",
                None,
                "ok",
                ToolResultStatus::Success,
            ))]),
        },
    );
    let request_id = request.event_id;

    dispatcher.publish(request).await.unwrap();
    dispatcher.flush().await;

    let seen = recorder.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let (failure, envelope) = &seen[0];
    assert!(failure.error.contains("invalid chat context"));
    assert_eq!(envelope.scope, scope);
    assert_eq!(envelope.correlation_id, Some(request_id));
    assert_eq!(envelope.causation_id, Some(request_id));
    assert_eq!(dispatcher.stats().dead_lettered, 0);
}
