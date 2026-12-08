//! 进程内 outbox，仅用于测试和原型。
//!
//! 该实现只验证“先发布、再标记”的流程；它不提供持久化或崩溃恢复。

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use crate::messaging::{BoxError, EventId, EventRecord, Outbox};

#[derive(Default)]
struct Inner {
    records: Vec<EventRecord>,
    published: HashSet<EventId>,
}

/// 进程内 `Outbox` 测试替身。
#[derive(Clone, Default)]
pub struct InMemoryOutbox {
    inner: Arc<Mutex<Inner>>,
}

impl InMemoryOutbox {
    /// 创建空 outbox。
    pub fn new() -> Self {
        Self::default()
    }

    /// 追加一条待发布记录。
    pub fn push(&self, record: EventRecord) {
        self.lock().records.push(record);
    }

    /// 当前待发布记录数量。
    pub fn pending_count(&self) -> usize {
        let inner = self.lock();
        inner
            .records
            .iter()
            .filter(|record| !inner.published.contains(&record.event_id))
            .count()
    }

    /// 当前总记录数量。
    pub fn len(&self) -> usize {
        self.lock().records.len()
    }

    /// 是否没有记录。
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
impl Outbox for InMemoryOutbox {
    async fn pending(&self, limit: usize) -> Result<Vec<EventRecord>, BoxError> {
        let inner = self.lock();
        Ok(inner
            .records
            .iter()
            .filter(|record| !inner.published.contains(&record.event_id))
            .take(limit)
            .cloned()
            .collect())
    }

    async fn mark_published(&self, event_id: EventId) -> Result<(), BoxError> {
        let mut inner = self.lock();
        if !inner
            .records
            .iter()
            .any(|record| record.event_id == event_id)
        {
            return Err(format!("outbox event `{event_id}` does not exist").into());
        }
        inner.published.insert(event_id);
        Ok(())
    }
}
