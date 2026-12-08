//! 消息契约：事件、信封、ID、消费者/生产者与发布端口。
//!
//! `messaging` 是叶子模块，不依赖领域、应用、运行时或基础设施。

pub mod consumer;
pub mod event;
pub mod event_store;
pub mod id;
pub mod outbox;
pub mod processed;
pub mod producer;
pub mod publisher;
pub mod record;
pub mod subscriber;

pub use consumer::Consumer;
pub use event::{BoxError, Event, EventEnvelope, EventError, EventScope};
pub use event_store::EventStore;
pub use id::{AgentStateId, EventId, RunId};
pub use outbox::Outbox;
pub use processed::ProcessedMessages;
pub use producer::Producer;
pub use publisher::{PublishError, Publisher};
pub use record::{CodecError, EventRecord, EventRegistry};
pub use subscriber::SubscriberId;
