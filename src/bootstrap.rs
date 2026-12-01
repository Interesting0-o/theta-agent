//! 装配辅助：把配置和基础设施实现注入运行时与服务，供 CLI 与测试复用。
//!
//! 只有装配代码可以同时依赖 `config`、`core`、`service` 与 `infrastructure`。

use std::sync::Arc;

use crate::config::config;
use crate::infrastructure::in_memory_repo::InMemoryRepository;
use crate::runtime::{Dispatcher, EventPublisher};
use crate::service::mailbox::AgentMailbox;

/// 按全局配置创建事件分发器。
pub fn dispatcher() -> Dispatcher {
    let config = config();
    Dispatcher::new(
        config.main_queue_capacity,
        config.subscriber_queue_capacity,
        config.dead_letter_capacity,
    )
}

/// 使用内存仓储创建 mailbox，适合原型和测试。
pub fn in_memory_mailbox(publisher: EventPublisher) -> AgentMailbox {
    AgentMailbox::new(Arc::new(InMemoryRepository::new()), Arc::new(publisher))
}
