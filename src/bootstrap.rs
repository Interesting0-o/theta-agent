//! 装配辅助：把配置和基础设施实现注入运行时与服务，供 CLI、App 与测试复用。
//!
//! 只有装配代码可以同时依赖 `config`、`runtime`、`service` 与 `infrastructure`。

use std::sync::Arc;

use crate::config::config;
use crate::infrastructure::in_memory_repo::InMemoryRepository;
use crate::runtime::{Dispatcher, EventPublisher, TaskGroup};
use crate::service::mailbox::AgentMailbox;

/// 按全局配置创建事件分发器。
pub fn dispatcher() -> Dispatcher {
    dispatcher_with_tasks(TaskGroup::new())
}

/// 使用外部任务组按全局配置创建事件分发器。
pub fn dispatcher_with_tasks(tasks: TaskGroup) -> Dispatcher {
    let config = config();
    Dispatcher::with_task_group(
        config.main_queue_capacity,
        config.subscriber_queue_capacity,
        config.dead_letter_capacity,
        tasks,
    )
}

/// 使用内存仓储创建 mailbox，适合原型和测试。
pub fn in_memory_mailbox(publisher: EventPublisher) -> AgentMailbox {
    in_memory_mailbox_with_tasks(publisher, TaskGroup::new())
}

/// 使用内存仓储和外部任务组创建 mailbox。
pub fn in_memory_mailbox_with_tasks(publisher: EventPublisher, tasks: TaskGroup) -> AgentMailbox {
    AgentMailbox::with_task_group(
        Arc::new(InMemoryRepository::new()),
        Arc::new(publisher),
        config().mailbox_queue_capacity,
        tasks,
    )
}
