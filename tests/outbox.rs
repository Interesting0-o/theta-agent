use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use theta::domain::events::agent::UserInput;
use theta::infrastructure::in_memory_outbox::InMemoryOutbox;
use theta::messaging::{AgentStateId, EventEnvelope, EventScope, PublishError, Publisher, RunId};
use theta::runtime::OutboxWorker;

#[derive(Default)]
struct RecordingPublisher {
    seen: Mutex<Vec<EventEnvelope>>,
    fail: AtomicBool,
}

#[async_trait]
impl Publisher for RecordingPublisher {
    async fn publish(&self, envelope: EventEnvelope) -> Result<(), PublishError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(PublishError::Closed);
        }
        self.seen.lock().unwrap().push(envelope);
        Ok(())
    }
}

fn scope() -> EventScope {
    EventScope::new(AgentStateId::new(), RunId::new())
}

fn record(
    registry: &theta::messaging::EventRegistry,
    sequence: u64,
    input: &str,
) -> theta::messaging::EventRecord {
    EventEnvelope::new(
        scope(),
        UserInput {
            input: input.to_string(),
        },
    )
    .with_sequence(sequence)
    .to_record(registry)
    .unwrap()
}

#[tokio::test]
async fn outbox_publishes_then_marks() {
    let registry = Arc::new(theta::bootstrap::event_registry());
    let outbox = Arc::new(InMemoryOutbox::new());
    outbox.push(record(&registry, 1, "one"));
    outbox.push(record(&registry, 2, "two"));

    let publisher = Arc::new(RecordingPublisher::default());
    let worker = OutboxWorker::new(outbox.clone(), publisher.clone(), Arc::clone(&registry), 10);

    assert_eq!(worker.run_once().await.unwrap(), 2);
    assert_eq!(outbox.pending_count(), 0);
    let seen = publisher.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(
        seen[0].payload.event_name(),
        theta::domain::events::agent::USER_INPUT_KIND
    );
    assert_eq!(seen[0].sequence, 1);
    assert_eq!(seen[1].sequence, 2);
}

#[tokio::test]
async fn publish_failure_leaves_record_pending() {
    let registry = Arc::new(theta::bootstrap::event_registry());
    let outbox = Arc::new(InMemoryOutbox::new());
    outbox.push(record(&registry, 1, "one"));

    let publisher = Arc::new(RecordingPublisher::default());
    publisher.fail.store(true, Ordering::SeqCst);
    let worker = OutboxWorker::new(outbox.clone(), publisher.clone(), Arc::clone(&registry), 10);

    assert!(worker.run_once().await.is_err());
    assert_eq!(outbox.pending_count(), 1);
    assert!(publisher.seen.lock().unwrap().is_empty());

    publisher.fail.store(false, Ordering::SeqCst);
    assert_eq!(worker.run_once().await.unwrap(), 1);
    assert_eq!(outbox.pending_count(), 0);
    assert_eq!(publisher.seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn batch_size_limits_each_run() {
    let registry = Arc::new(theta::bootstrap::event_registry());
    let outbox = Arc::new(InMemoryOutbox::new());
    for sequence in 1..=3 {
        outbox.push(record(&registry, sequence, "input"));
    }

    let publisher = Arc::new(RecordingPublisher::default());
    let worker = OutboxWorker::new(outbox.clone(), publisher.clone(), Arc::clone(&registry), 2);

    assert_eq!(worker.run_once().await.unwrap(), 2);
    assert_eq!(outbox.pending_count(), 1);
    assert_eq!(worker.run_once().await.unwrap(), 1);
    assert_eq!(outbox.pending_count(), 0);
}
