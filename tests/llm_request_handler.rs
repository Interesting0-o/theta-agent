mod common;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use common::{MockServer, llm_config, text_response};
use theta::application::handlers::llm_request::LlmRequestHandler;
use theta::domain::conversation::{
    AssistantMessage, ChatModel, ChatModelError, ChatRequest, ChatResponse, Message, ToolResult,
    ToolResultStatus,
};
use theta::domain::events::agent::{ContextEvent, LLMFailed, LLMRequest};
use theta::messaging::{
    AgentStateId, BoxError, Consumer, EventEnvelope, EventScope, RunId, SubscriberId,
};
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
    dispatcher
        .subscribe::<ContextEvent, _>(SubscriberId::new("test.recorder"), Arc::clone(&recorder));

    let server = MockServer::start(vec![text_response("hello from mock")]);
    let llm = LlmService::with_config(llm_config(server.base_url())).unwrap();
    dispatcher.subscribe::<LLMRequest, _>(
        SubscriberId::new("test.llm_handler"),
        LlmRequestHandler::new(Arc::new(dispatcher.publisher()), Arc::new(llm)),
    );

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
    assert_eq!(response.texts(), vec!["hello from mock"]);
    assert_eq!(response.usage().total_tokens, Some(3));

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
    dispatcher
        .subscribe::<ContextEvent, _>(SubscriberId::new("test.recorder"), Arc::clone(&recorder));

    let llm = LlmService::with_config(llm_config("http://127.0.0.1:1/v1")).unwrap();
    dispatcher.subscribe::<LLMRequest, _>(
        SubscriberId::new("test.llm_handler"),
        LlmRequestHandler::new(Arc::new(dispatcher.publisher()), Arc::new(llm)),
    );

    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    let request = EventEnvelope::new(
        scope,
        LLMRequest {
            request: ChatRequest::new(vec![Message::from(
                ToolResult::new("missing", None, "ok", ToolResultStatus::Success).unwrap(),
            )]),
        },
    );
    let request_id = request.event_id;

    dispatcher.publish(request).await.unwrap();
    dispatcher.flush().await;

    let seen = recorder.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let (failure, envelope) = &seen[0];
    assert!(failure.error.contains("invalid chat request"));
    assert_eq!(envelope.scope, scope);
    assert_eq!(envelope.correlation_id, Some(request_id));
    assert_eq!(envelope.causation_id, Some(request_id));
    assert_eq!(dispatcher.stats().dead_lettered, 0);
}

struct FakeChatModel;

#[async_trait]
impl ChatModel for FakeChatModel {
    async fn complete(&self, request: ChatRequest) -> Result<ChatResponse, ChatModelError> {
        let text = request
            .messages()
            .last()
            .and_then(|message| message.first_text())
            .unwrap_or_default();
        Ok(ChatResponse::new(AssistantMessage::from_text(format!(
            "fake: {text}"
        ))))
    }
}

#[tokio::test]
async fn llm_request_handler_depends_on_chat_model_contract() {
    let dispatcher = Dispatcher::default();
    let recorder = Arc::new(CompletionRecorder::default());
    dispatcher
        .subscribe::<ContextEvent, _>(SubscriberId::new("test.recorder"), Arc::clone(&recorder));

    dispatcher.subscribe::<LLMRequest, _>(
        SubscriberId::new("test.llm_handler"),
        LlmRequestHandler::new(Arc::new(dispatcher.publisher()), Arc::new(FakeChatModel)),
    );

    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    let request = EventEnvelope::new(
        scope,
        LLMRequest {
            request: ChatRequest::from_user("hi"),
        },
    );

    dispatcher.publish(request).await.unwrap();
    dispatcher.flush().await;

    let seen = recorder.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0.texts(), vec!["fake: hi"]);
    assert_eq!(dispatcher.stats().dead_lettered, 0);
}
