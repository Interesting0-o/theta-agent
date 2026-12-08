//! 事件日志读取与追加端口。

use async_trait::async_trait;

use super::event::BoxError;
use super::id::AgentStateId;
use super::record::EventRecord;

/// 按会话追加和读取事件日志。
///
/// 持久化实现必须保证 `(state_id, sequence)` 唯一、`event_id` 全局唯一；
/// 追加应与状态 CAS 和 outbox 写入处于同一事务。
#[async_trait]
pub trait EventStore: Send + Sync + 'static {
    /// 追加一批已提交的 domain events。
    async fn append(&self, records: &[EventRecord]) -> Result<(), BoxError>;

    /// 读取指定会话中 `sequence > after` 的事件，按 sequence 升序返回。
    async fn load(&self, state_id: AgentStateId, after: u64) -> Result<Vec<EventRecord>, BoxError>;
}
