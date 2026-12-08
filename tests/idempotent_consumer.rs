use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use theta::infrastructure::in_memory_processed::InMemoryProcessedMessages;
use theta::messaging::{
    AgentStateId, BoxError, Consumer, Event, EventEnvelope, EventScope, RunId, SubscriberId,
};
use theta::runtime::{Dispatcher, IdempotentConsumer};

const SUBSCRIBER: SubscriberId = SubscriberId::new("test.idempotent");

#[derive(Debug)]
struct TestEvent;

impl Event for TestEvent {
    fn event_name(&self) -> &'static str {
        "theta.test.idempotent_event.v1"
    }
}

#[derive(Default)]
struct Counter {
    count: AtomicUsize,
}

#[async_trait]
impl Consumer<TestEvent> for Counter {
    async fn consume(
        &self,
        _event: Arc<TestEvent>,
        _envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        self.count.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[derive(Default)]
struct FailOnce {
    attempts: AtomicUsize,
    successes: AtomicUsize,
}

#[async_trait]
impl Consumer<TestEvent> for FailOnce {
    async fn consume(
        &self,
        _event: Arc<TestEvent>,
        _envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        if self.attempts.fetch_add(1, Ordering::SeqCst) == 0 {
            return Err("first attempt fails".into());
        }
        self.successes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn scope() -> EventScope {
    EventScope::new(AgentStateId::new(), RunId::new())
}

#[tokio::test]
async fn duplicate_delivery_is_processed_once() {
    let dispatcher = Dispatcher::default();
    let processed = Arc::new(InMemoryProcessedMessages::new());
    let counter = Arc::new(Counter::default());
    let consumer = Arc::new(IdempotentConsumer::new(
        SUBSCRIBER,
        Arc::clone(&counter),
        processed,
    ));
    dispatcher.subscribe::<TestEvent, _>(SUBSCRIBER, consumer);

    let envelope = EventEnvelope::new(scope(), TestEvent);
    dispatcher.publish(envelope.clone()).await.unwrap();
    dispatcher.publish(envelope).await.unwrap();
    dispatcher.flush().await;

    assert_eq!(counter.count.load(Ordering::SeqCst), 1);
    // 去重跳过也是一次成功的消费投递。
    assert_eq!(dispatcher.stats().delivered, 2);
    assert_eq!(dispatcher.stats().dead_lettered, 0);
}

#[tokio::test]
async fn different_events_are_processed() {
    let dispatcher = Dispatcher::default();
    let processed = Arc::new(InMemoryProcessedMessages::new());
    let counter = Arc::new(Counter::default());
    let consumer = Arc::new(IdempotentConsumer::new(
        SUBSCRIBER,
        Arc::clone(&counter),
        processed,
    ));
    dispatcher.subscribe::<TestEvent, _>(SUBSCRIBER, consumer);

    dispatcher
        .publish(EventEnvelope::new(scope(), TestEvent))
        .await
        .unwrap();
    dispatcher
        .publish(EventEnvelope::new(scope(), TestEvent))
        .await
        .unwrap();
    dispatcher.flush().await;

    assert_eq!(counter.count.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn failed_consumption_is_retried() {
    let dispatcher = Dispatcher::default();
    let processed = Arc::new(InMemoryProcessedMessages::new());
    let consumer_state = Arc::new(FailOnce::default());
    let consumer = Arc::new(IdempotentConsumer::new(
        SUBSCRIBER,
        Arc::clone(&consumer_state),
        processed,
    ));
    dispatcher.subscribe::<TestEvent, _>(SUBSCRIBER, consumer);

    let envelope = EventEnvelope::new(scope(), TestEvent);
    dispatcher.publish(envelope.clone()).await.unwrap();
    dispatcher.flush().await;
    assert_eq!(dispatcher.stats().dead_lettered, 1);

    dispatcher.publish(envelope.clone()).await.unwrap();
    dispatcher.flush().await;
    dispatcher.publish(envelope).await.unwrap();
    dispatcher.flush().await;

    assert_eq!(consumer_state.attempts.load(Ordering::SeqCst), 2);
    assert_eq!(consumer_state.successes.load(Ordering::SeqCst), 1);
    assert_eq!(dispatcher.stats().dead_lettered, 1);
}
