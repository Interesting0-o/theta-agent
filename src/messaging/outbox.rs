//! Outbox 投递端口。

use async_trait::async_trait;

use super::event::BoxError;
use super::id::EventId;
use super::record::EventRecord;

/// 待发布事件的 outbox。
///
/// 语义固定为：先 `pending` 读取，发布成功后 `mark_published`。发布后崩溃会
/// 导致重复发布，由消费侧 `ProcessedMessages` 去重；先标记后发布则会丢事件。
#[async_trait]
pub trait Outbox: Send + Sync + 'static {
    /// 按写入顺序读取最多 `limit` 条未发布记录。
    async fn pending(&self, limit: usize) -> Result<Vec<EventRecord>, BoxError>;

    /// 标记事件已经成功发布。
    async fn mark_published(&self, event_id: EventId) -> Result<(), BoxError>;
}
