//! 消费去重端口。

use async_trait::async_trait;

use super::event::BoxError;
use super::id::EventId;
use super::subscriber::SubscriberId;

/// 记录某个订阅者已经处理过哪些事件。
///
/// 该端口用于 at-least-once 投递下的消费去重。普通消费者可以采用
/// “先查、消费成功后标记”的流程；会修改聚合状态的消费者不能只依赖这个
/// 端口，必须把标记写入与状态、事件、outbox 相同的持久化事务。
#[async_trait]
pub trait ProcessedMessages: Send + Sync + 'static {
    /// 该订阅者是否已经成功处理过该事件。
    async fn contains(&self, subscriber: SubscriberId, event_id: EventId)
    -> Result<bool, BoxError>;

    /// 标记该订阅者已成功处理该事件。
    async fn mark(&self, subscriber: SubscriberId, event_id: EventId) -> Result<(), BoxError>;
}
