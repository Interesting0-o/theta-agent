//! 发布端口与发布错误。

use async_trait::async_trait;

use super::event::EventEnvelope;

/// 发布事件时的错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublishError {
    /// 事件队列已关闭，通常表示后台 worker 已退出。
    Closed,
}

impl std::fmt::Display for PublishError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Closed => write!(f, "event bus is closed"),
        }
    }
}

impl std::error::Error for PublishError {}

/// 只需要发布能力的事件端口。
///
/// 应用服务依赖这个端口，而不是具体的总线实现；运行时负责提供实现。
#[async_trait]
pub trait Publisher: Send + Sync + 'static {
    /// 发布一个事件信封。
    async fn publish(&self, envelope: EventEnvelope) -> Result<(), PublishError>;
}
