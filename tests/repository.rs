use std::sync::Arc;

use theta::domain::agent::state::{AgentState, AgentStateError, AgentStateRepository};
use theta::domain::conversation::Message;
use theta::infrastructure::in_memory_repo::InMemoryRepository;
use theta::messaging::AgentStateId;

fn state(state_id: AgentStateId) -> Arc<AgentState> {
    Arc::new(AgentState::new(state_id))
}

#[tokio::test]
async fn create_and_get_roundtrip() {
    let repo = InMemoryRepository::new();
    let state_id = AgentStateId::new();

    repo.create(state(state_id)).await.unwrap();

    let loaded = repo.get(state_id).await.unwrap().expect("state exists");
    assert_eq!(loaded.state_id(), state_id);
    assert!(loaded.context().is_empty());
    assert_eq!(loaded.revision(), 0);
    assert_eq!(repo.len(), 1);
}

#[tokio::test]
async fn create_rejects_duplicate_ids() {
    let repo = InMemoryRepository::new();
    let state_id = AgentStateId::new();

    repo.create(state(state_id)).await.unwrap();
    let error = repo.create(state(state_id)).await.unwrap_err();

    assert!(matches!(
        error,
        AgentStateError::AlreadyExists(existing) if existing == state_id
    ));
    assert_eq!(repo.len(), 1);
}

#[tokio::test]
async fn update_replaces_existing_state_and_bumps_revision() {
    let repo = InMemoryRepository::new();
    let state_id = AgentStateId::new();

    repo.create(state(state_id)).await.unwrap();

    let mut updated = AgentState::new(state_id);
    updated.append_message(Message::user("hello"));
    repo.update(state_id, 0, Arc::new(updated)).await.unwrap();

    let loaded = repo.get(state_id).await.unwrap().unwrap();
    assert_eq!(loaded.context().len(), 1);
    assert_eq!(loaded.revision(), 1);
}

#[tokio::test]
async fn update_rejects_stale_revision() {
    let repo = InMemoryRepository::new();
    let state_id = AgentStateId::new();

    repo.create(state(state_id)).await.unwrap();
    let mut updated = AgentState::new(state_id);
    updated.append_message(Message::user("first"));
    repo.update(state_id, 0, Arc::new(updated)).await.unwrap();

    let mut stale = AgentState::new(state_id);
    stale.append_message(Message::user("stale"));
    let error = repo.update(state_id, 0, Arc::new(stale)).await.unwrap_err();

    assert!(matches!(
        error,
        AgentStateError::RevisionConflict {
            expected: 0,
            actual: 1
        }
    ));
}

#[tokio::test]
async fn update_rejects_missing_state() {
    let repo = InMemoryRepository::new();
    let state_id = AgentStateId::new();

    let error = repo.update(state_id, 0, state(state_id)).await.unwrap_err();

    assert!(matches!(
        error,
        AgentStateError::NotFound(missing) if missing == state_id
    ));
}

#[tokio::test]
async fn update_rejects_mismatched_state_id() {
    let repo = InMemoryRepository::new();
    let state_id = AgentStateId::new();
    let other = AgentStateId::new();

    repo.create(state(state_id)).await.unwrap();
    let error = repo.update(state_id, 0, state(other)).await.unwrap_err();

    assert!(matches!(
        error,
        AgentStateError::StateIdMismatch { expected, actual }
            if expected == state_id && actual == other
    ));
}

#[tokio::test]
async fn get_missing_state_returns_none() {
    let repo = InMemoryRepository::new();

    assert!(repo.get(AgentStateId::new()).await.unwrap().is_none());
    assert!(repo.is_empty());
}

#[tokio::test]
async fn delete_reports_whether_state_existed() {
    let repo = InMemoryRepository::new();
    let state_id = AgentStateId::new();

    repo.create(state(state_id)).await.unwrap();

    assert!(repo.delete(state_id).await.unwrap());
    assert!(!repo.delete(state_id).await.unwrap());
    assert!(repo.get(state_id).await.unwrap().is_none());
    assert!(repo.is_empty());
}
