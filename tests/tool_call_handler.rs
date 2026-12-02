use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::json;
use theta::application::handlers::tool_call::{ToolCallHandler, ToolExecutor};
use theta::domain::conversation::ToolCall;
use theta::domain::events::agent::{
    ContextEvent, ToolCallFailed, ToolCallRequest, ToolCallResponse,
};
use theta::messaging::{AgentStateId, BoxError, Consumer, EventEnvelope, EventScope, RunId};
use theta::runtime::Dispatcher;

fn tool_call(id: &str) -> ToolCall {
    ToolCall::new(id, "echo", json!({}))
}

struct FailingExecutor {
    message: String,
}

#[async_trait]
impl ToolExecutor for FailingExecutor {
    async fn execute(&self, _call: &ToolCall) -> Result<String, BoxError> {
        Err(self.message.clone().into())
    }
}

#[derive(Default)]
struct ResultRecorder {
    responses: Mutex<Vec<ToolCallResponse>>,
    failures: Mutex<Vec<ToolCallFailed>>,
    envelopes: Mutex<Vec<EventEnvelope>>,
}

#[async_trait]
impl Consumer<ContextEvent> for ResultRecorder {
    async fn consume(
        &self,
        event: Arc<ContextEvent>,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        match event.as_ref() {
            ContextEvent::ToolCallResponse(event) => {
                self.responses.lock().unwrap().push(event.clone());
            }
            ContextEvent::ToolCallFailed(event) => {
                self.failures.lock().unwrap().push(event.clone());
            }
            _ => {}
        }
        self.envelopes.lock().unwrap().push(envelope.clone());
        Ok(())
    }
}

#[tokio::test]
async fn tool_failure_is_published_as_effect_result() {
    let dispatcher = Dispatcher::default();
    let recorder = Arc::new(ResultRecorder::default());
    dispatcher.subscribe::<ContextEvent, _>(Arc::clone(&recorder));
    dispatcher.subscribe::<ToolCallRequest, _>(ToolCallHandler::with_executor(
        Arc::new(dispatcher.publisher()),
        Arc::new(FailingExecutor {
            message: "disk full".to_string(),
        }),
    ));

    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    let request = EventEnvelope::new(
        scope,
        ToolCallRequest {
            calls: vec![tool_call("call_1")],
        },
    );
    let request_id = request.event_id;

    dispatcher.publish(request).await.unwrap();
    dispatcher.flush().await;

    let failures = recorder.failures.lock().unwrap();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].calls.len(), 1);
    assert_eq!(failures[0].calls[0].call_id, "call_1");
    assert!(failures[0].error.contains("disk full"));
    assert!(recorder.responses.lock().unwrap().is_empty());

    let envelopes = recorder.envelopes.lock().unwrap();
    assert_eq!(envelopes.len(), 1);
    assert_eq!(envelopes[0].scope, scope);
    assert_eq!(envelopes[0].correlation_id, Some(request_id));
    assert_eq!(envelopes[0].causation_id, Some(request_id));
    assert_eq!(dispatcher.stats().dead_lettered, 0);
}

#[tokio::test]
async fn successful_tool_call_is_published_as_response() {
    struct EchoExecutor;

    #[async_trait]
    impl ToolExecutor for EchoExecutor {
        async fn execute(&self, _call: &ToolCall) -> Result<String, BoxError> {
            Ok("ok".to_string())
        }
    }

    let dispatcher = Dispatcher::default();
    let recorder = Arc::new(ResultRecorder::default());
    dispatcher.subscribe::<ContextEvent, _>(Arc::clone(&recorder));
    dispatcher.subscribe::<ToolCallRequest, _>(ToolCallHandler::with_executor(
        Arc::new(dispatcher.publisher()),
        Arc::new(EchoExecutor),
    ));

    dispatcher
        .publish(EventEnvelope::new(
            EventScope::new(AgentStateId::new(), RunId::new()),
            ToolCallRequest {
                calls: vec![tool_call("call_1")],
            },
        ))
        .await
        .unwrap();
    dispatcher.flush().await;

    let responses = recorder.responses.lock().unwrap();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].results.len(), 1);
    assert_eq!(responses[0].results[0].call_id, "call_1");
    assert_eq!(responses[0].results[0].content, "ok");
    assert!(recorder.failures.lock().unwrap().is_empty());
    assert_eq!(dispatcher.stats().dead_lettered, 0);
}
