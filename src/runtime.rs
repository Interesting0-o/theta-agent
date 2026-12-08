//! 事件运行时：实现 `messaging` 契约，负责投递、背压、死信与统计。
//!
//! 该层不读取全局配置、不认识领域和业务流程；具体实现由装配层构造并注入。

pub mod dead_letter;
pub mod dispatcher;
pub mod idempotent;
pub mod outbox;
pub mod publisher;
pub mod stats;
pub mod subscriber;
pub mod task_group;

pub use dead_letter::{DeadLetter, DeadLetterQueue};
pub use dispatcher::Dispatcher;
pub use idempotent::IdempotentConsumer;
pub use outbox::OutboxWorker;
pub use publisher::EventPublisher;
pub use stats::DispatchStats;
pub use task_group::{TaskGroup, TaskGroupReport, TaskPanic};
