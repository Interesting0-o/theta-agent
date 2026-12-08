//! 进程内的消费去重存储，仅用于测试和原型。
//!
//! 该实现只能证明去重流程；它不提供持久化、崩溃恢复或跨进程去重。

use std::collections::HashSet;
use std::sync::Mutex;

use async_trait::async_trait;

use crate::messaging::{BoxError, EventId, ProcessedMessages, SubscriberId};

/// 进程内 `ProcessedMessages` 测试替身。
#[derive(Default)]
pub struct InMemoryProcessedMessages {
    seen: Mutex<HashSet<(SubscriberId, EventId)>>,
}

impl InMemoryProcessedMessages {
    /// 创建空的去重存储。
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl ProcessedMessages for InMemoryProcessedMessages {
    async fn contains(
        &self,
        subscriber: SubscriberId,
        event_id: EventId,
    ) -> Result<bool, BoxError> {
        Ok(self
            .seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains(&(subscriber, event_id)))
    }

    async fn mark(&self, subscriber: SubscriberId, event_id: EventId) -> Result<(), BoxError> {
        self.seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert((subscriber, event_id));
        Ok(())
    }
}
