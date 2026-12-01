//! 只暴露发布能力的事件总线句柄。

use std::sync::Arc;
use std::sync::atomic::Ordering;

use tokio::sync::mpsc;

use crate::messaging::{EventEnvelope, PublishError, Publisher};

use super::dispatcher::Shared;

/// 只暴露发布能力的事件总线句柄。
///
/// 由 [`crate::runtime::Dispatcher::publisher`] 创建，供需要回发事件的消费者
/// 或节点使用，避免它们拿到订阅表、统计、死信等管理接口。所有句柄共享同一条
/// 主事件队列。
#[derive(Clone)]
pub struct EventPublisher {
    /// 发布端：事件信封通过它进入有界队列。
    pub(super) tx: mpsc::Sender<Arc<EventEnvelope>>,
    /// 用于 pending 记账和 published 统计。
    pub(super) shared: Arc<Shared>,
}

impl EventPublisher {
    /// 创建发布句柄。
    pub(super) fn new(tx: mpsc::Sender<Arc<EventEnvelope>>, shared: Arc<Shared>) -> Self {
        Self { tx, shared }
    }

    /// 发布一个事件信封。
    ///
    /// 只保证事件成功入队，不等待消费者处理完成；需要等待时调用
    /// [`crate::runtime::Dispatcher::flush`]。
    pub async fn publish(&self, envelope: EventEnvelope) -> Result<(), PublishError> {
        self.publish_shared(Arc::new(envelope)).await
    }

    /// 发布一个已经包在 `Arc` 中的事件信封。
    ///
    /// 队列满时会等待，形成向生产者的背压。
    pub async fn publish_shared(&self, envelope: Arc<EventEnvelope>) -> Result<(), PublishError> {
        // 先增加 pending，避免 flush 在事件真正入队前提前返回。
        self.shared.begin_pending();
        let mut pending = PendingGuard {
            shared: &self.shared,
            armed: true,
        };
        if self.tx.send(envelope).await.is_err() {
            return Err(PublishError::Closed);
        }
        pending.armed = false;
        self.shared
            .metrics
            .published
            .fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

#[async_trait::async_trait]
impl Publisher for EventPublisher {
    async fn publish(&self, envelope: EventEnvelope) -> Result<(), PublishError> {
        EventPublisher::publish(self, envelope).await
    }
}

/// 发布期间的 pending 守卫。
///
/// 发布 future 在入队前被取消时，由 `Drop` 归还 pending，
/// 避免 `flush` 永久等待。成功入队后置 `armed = false`，
/// 后续 pending 由 worker 和消费者负责归还。
struct PendingGuard<'a> {
    shared: &'a Shared,
    armed: bool,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.shared.finish_pending();
        }
    }
}
