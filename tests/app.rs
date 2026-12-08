mod common;

use std::sync::Arc;

use async_trait::async_trait;
use common::llm_config;
use theta::app::App;
use theta::messaging::{
    AgentStateId, BoxError, Event, EventEnvelope, EventError, EventScope, Producer, RunId,
};
use theta::service::llm::LlmService;

struct Ping;

impl Event for Ping {
    fn event_name(&self) -> &'static str {
        "theta.test.ping.v1"
    }
}

struct VecProducer {
    events: std::vec::IntoIter<Arc<EventEnvelope>>,
}

impl VecProducer {
    fn new(events: Vec<Arc<EventEnvelope>>) -> Self {
        Self {
            events: events.into_iter(),
        }
    }
}

#[async_trait]
impl Producer for VecProducer {
    async fn next(&mut self) -> Result<Option<Arc<EventEnvelope>>, BoxError> {
        Ok(self.events.next())
    }
}

struct FailingProducer;

#[async_trait]
impl Producer for FailingProducer {
    async fn next(&mut self) -> Result<Option<Arc<EventEnvelope>>, BoxError> {
        Err("producer failed".into())
    }
}

fn app() -> App {
    let llm = LlmService::with_config(llm_config("http://127.0.0.1:1/v1")).unwrap();
    App::new(Arc::new(llm))
}

#[tokio::test]
async fn app_runs_producer_then_shuts_down() {
    let app = app();
    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    let events = vec![
        Arc::new(EventEnvelope::new(scope, Ping)),
        Arc::new(EventEnvelope::new(scope, Ping)),
    ];

    let report = app.run(VecProducer::new(events)).await.unwrap();
    assert_eq!(report.events, 2);
    assert_eq!(report.delivered, 0);
    assert_eq!(report.dead_lettered, 0);
    assert_eq!(app.stats().pending, 0);

    let report = app.shutdown().await;
    assert!(report.panics.is_empty());
}

#[tokio::test]
async fn app_propagates_producer_errors() {
    let app = app();

    let error = app.run(FailingProducer).await.unwrap_err();
    assert!(matches!(error, EventError::Producer { .. }));

    let report = app.shutdown().await;
    assert!(report.panics.is_empty());
}
