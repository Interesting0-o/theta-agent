use std::sync::Arc;

use async_trait::async_trait;

use super::event::{BoxError, Event, EventEnvelope};

/// 事件消费者。
///
/// 消费者对事件类型是泛型的，同一个类型可以为多种事件分别实现 [`Consumer`]，
/// 然后分别订阅。分发器为每个订阅维护独立队列，因此同一订阅的事件串行处理、
/// 保证顺序；不同订阅之间可以并发。
///
/// 订阅者的稳定身份由 [`crate::messaging::SubscriberId`] 在订阅时显式提供，
/// 不从消费者类型名推导。
#[async_trait]
pub trait Consumer<E: Event>: Send + Sync + 'static {
    /// 处理一个事件。
    ///
    /// `event` 是 downcast 后的业务事件，`envelope` 保留 `event_id`、
    /// `state_id`、`correlation_id` 等路由和因果元数据。返回 `Err` 时事件会
    /// 进入死信队列，不会影响其他消费者。
    async fn consume(&self, event: Arc<E>, envelope: &EventEnvelope) -> Result<(), BoxError>;
}

/// 让 `Arc<C>` 也能直接注册为消费者，便于在多个地方共享同一个实例。
#[async_trait]
impl<E: Event, C: Consumer<E> + ?Sized> Consumer<E> for Arc<C> {
    async fn consume(&self, event: Arc<E>, envelope: &EventEnvelope) -> Result<(), BoxError> {
        (**self).consume(event, envelope).await
    }
}
