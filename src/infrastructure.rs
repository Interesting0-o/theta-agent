//! 持久化与外部协议适配等基础设施实现。

pub(crate) mod genai_adapter;
pub(crate) mod genai_mapping;
pub mod in_memory_event_store;
pub mod in_memory_outbox;
pub mod in_memory_processed;
pub mod in_memory_repo;
