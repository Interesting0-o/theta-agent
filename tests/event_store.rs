use theta::domain::events::agent::UserInput;
use theta::infrastructure::in_memory_event_store::InMemoryEventStore;
use theta::messaging::{
    AgentStateId, EventEnvelope, EventRecord, EventRegistry, EventScope, EventStore, RunId,
};

fn record(
    registry: &EventRegistry,
    state_id: AgentStateId,
    sequence: u64,
    input: &str,
) -> EventRecord {
    EventEnvelope::new(
        EventScope::new(state_id, RunId::new()),
        UserInput {
            input: input.to_string(),
        },
    )
    .with_sequence(sequence)
    .to_record(registry)
    .unwrap()
}

#[tokio::test]
async fn events_are_loaded_in_sequence_order() {
    let registry = theta::bootstrap::event_registry();
    let state_id = AgentStateId::new();
    let other_id = AgentStateId::new();
    let store = InMemoryEventStore::new();

    store
        .append(&[
            record(&registry, state_id, 2, "two"),
            record(&registry, state_id, 1, "one"),
            record(&registry, other_id, 1, "other"),
        ])
        .await
        .unwrap();

    let records = store.load(state_id, 0).await.unwrap();
    assert_eq!(
        records
            .iter()
            .map(|record| record.sequence)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert!(records.iter().all(|record| record.state_id == state_id));

    let records = store.load(state_id, 1).await.unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].sequence, 2);

    let records = store.load(other_id, 0).await.unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].state_id, other_id);
}

#[tokio::test]
async fn duplicate_event_id_is_rejected() {
    let registry = theta::bootstrap::event_registry();
    let state_id = AgentStateId::new();
    let store = InMemoryEventStore::new();
    let event = record(&registry, state_id, 1, "one");

    store.append(std::slice::from_ref(&event)).await.unwrap();
    let error = store
        .append(std::slice::from_ref(&event))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("duplicate event id"));
    assert_eq!(store.len(), 1);
}

#[tokio::test]
async fn duplicate_sequence_is_rejected_without_partial_append() {
    let registry = theta::bootstrap::event_registry();
    let state_id = AgentStateId::new();
    let store = InMemoryEventStore::new();
    let first = record(&registry, state_id, 1, "one");
    store.append(std::slice::from_ref(&first)).await.unwrap();

    let duplicate_sequence = record(&registry, state_id, 1, "again");
    let error = store
        .append(&[record(&registry, state_id, 2, "two"), duplicate_sequence])
        .await
        .unwrap_err();
    assert!(error.to_string().contains("duplicate sequence"));
    assert_eq!(store.len(), 1);
    assert_eq!(store.load(state_id, 0).await.unwrap().len(), 1);
}
