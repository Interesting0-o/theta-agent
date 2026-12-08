//! Outbox 投递循环。

use std::sync::Arc;

use crate::messaging::{BoxError, EventRegistry, Outbox, Publisher};

/// 从 outbox 读取记录、解码并发布。
///
/// 顺序固定为：`pending -> decode -> publish -> mark_published`。发布成功后
/// 标记失败会在下一轮重复发布；消费侧必须按 `event_id` 去重。
pub struct OutboxWorker {
    outbox: Arc<dyn Outbox>,
    publisher: Arc<dyn Publisher>,
    registry: Arc<EventRegistry>,
    batch_size: usize,
}

impl OutboxWorker {
    /// 创建 outbox worker。
    pub fn new(
        outbox: Arc<dyn Outbox>,
        publisher: Arc<dyn Publisher>,
        registry: Arc<EventRegistry>,
        batch_size: usize,
    ) -> Self {
        Self {
            outbox,
            publisher,
            registry,
            batch_size: batch_size.max(1),
        }
    }

    /// 执行一轮投递，返回本轮成功发布并标记的记录数。
    ///
    /// 任一记录解码、发布或标记失败都会立即返回错误；未标记的记录保持
    /// pending，等待下一轮重试。
    pub async fn run_once(&self) -> Result<usize, BoxError> {
        let records = self.outbox.pending(self.batch_size).await?;
        let mut published = 0;
        for record in records {
            let event_id = record.event_id;
            let envelope = record.into_envelope(&self.registry)?;
            self.publisher.publish(envelope).await?;
            self.outbox.mark_published(event_id).await?;
            published += 1;
        }
        Ok(published)
    }
}
