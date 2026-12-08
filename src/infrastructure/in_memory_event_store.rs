//! 进程内事件日志，仅用于测试和语义验证。
//!
//! 该实现验证唯一约束和读取顺序；它不提供持久化或崩溃恢复。

use std::collections::HashSet;
use std::sync::Mutex;

use async_trait::async_trait;

use crate::messaging::{AgentStateId, BoxError, EventId, EventRecord, EventStore};

#[derive(Default)]
struct Inner {
    records: Vec<EventRecord>,
    event_ids: HashSet<EventId>,
    sequences: HashSet<(AgentStateId, u64)>,
}

/// 进程内 `EventStore` 测试替身。
#[derive(Default)]
pub struct InMemoryEventStore {
    inner: Mutex<Inner>,
}

impl InMemoryEventStore {
    /// 创建空事件日志。
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前保存的事件数量。
    pub fn len(&self) -> usize {
        self.lock().records.len()
    }

    /// 是否没有事件。
    pub fn is_empty(&self) -> bool {
        self.lock().records.is_empty()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[async_trait]
impl EventStore for InMemoryEventStore {
    async fn append(&self, records: &[EventRecord]) -> Result<(), BoxError> {
        let mut inner = self.lock();
        let mut event_ids = inner.event_ids.clone();
        let mut sequences = inner.sequences.clone();

        for record in records {
            if !event_ids.insert(record.event_id) {
                return Err(format!("duplicate event id `{}`", record.event_id).into());
            }
            if !sequences.insert((record.state_id, record.sequence)) {
                return Err(format!(
                    "duplicate sequence `{}` for state `{}`",
                    record.sequence, record.state_id
                )
                .into());
            }
        }

        inner.event_ids = event_ids;
        inner.sequences = sequences;
        inner.records.extend(records.iter().cloned());
        Ok(())
    }

    async fn load(&self, state_id: AgentStateId, after: u64) -> Result<Vec<EventRecord>, BoxError> {
        let inner = self.lock();
        let mut records: Vec<_> = inner
            .records
            .iter()
            .filter(|record| record.state_id == state_id && record.sequence > after)
            .cloned()
            .collect();
        records.sort_by_key(|record| record.sequence);
        Ok(records)
    }
}
