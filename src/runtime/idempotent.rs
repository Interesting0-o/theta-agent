//! 基于 `ProcessedMessages` 的消费去重包装。

use std::sync::Arc;

use async_trait::async_trait;

use crate::messaging::{BoxError, Consumer, Event, EventEnvelope, ProcessedMessages, SubscriberId};

/// 在消费者外层按 `(subscriber_id, event_id)` 去重。
///
/// 该包装适合不直接修改聚合状态、或副作用本身可幂等的消费者。它会先检查
/// 去重记录，消费成功后再标记；如果“消费成功、标记前崩溃”，事件会再次投递，
/// 因此副作用仍需幂等。会修改聚合状态的消费者必须把提取标记放进 UoW，
/// 与状态、事件和 outbox 同事务提交。
pub struct IdempotentConsumer<C> {
    subscriber: SubscriberId,
    inner: Arc<C>,
    processed: Arc<dyn ProcessedMessages>,
}

impl<C> IdempotentConsumer<C> {
    /// 创建去重包装。
    ///
    /// 注册到 [`crate::runtime::Dispatcher`] 时必须使用同一个
    /// [`SubscriberId`]。
    pub fn new(
        subscriber: SubscriberId,
        inner: Arc<C>,
        processed: Arc<dyn ProcessedMessages>,
    ) -> Self {
        Self {
            subscriber,
            inner,
            processed,
        }
    }

    /// 该包装使用的订阅者标识。
    pub fn subscriber_id(&self) -> SubscriberId {
        self.subscriber
    }
}

#[async_trait]
impl<E, C> Consumer<E> for IdempotentConsumer<C>
where
    E: Event,
    C: Consumer<E>,
{
    async fn consume(&self, event: Arc<E>, envelope: &EventEnvelope) -> Result<(), BoxError> {
        let event_id = envelope.event_id;
        if self.processed.contains(self.subscriber, event_id).await? {
            return Ok(());
        }

        self.inner.consume(event, envelope).await?;
        self.processed.mark(self.subscriber, event_id).await
    }
}
