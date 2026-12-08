//! 装配辅助：把配置和基础设施实现注入运行时与服务，供 CLI、App 与测试复用。
//!
//! 只有装配代码可以同时依赖 `config`、`runtime`、`service` 与 `infrastructure`。

use std::sync::Arc;

use crate::config::config;
use crate::domain::events::agent::{
    LLM_COMPLETED_KIND, LLM_FAILED_KIND, LLM_REQUEST_KIND, LLMCompleted, LLMFailed, LLMRequest,
    TOOL_CALL_FAILED_KIND, TOOL_CALL_REQUEST_KIND, TOOL_CALL_RESPONSE_KIND, ToolCallFailed,
    ToolCallRequest, ToolCallResponse, USER_INPUT_KIND, UserInput,
};
use crate::infrastructure::in_memory_repo::InMemoryRepository;
use crate::messaging::{EventRegistry, SubscriberId};
use crate::runtime::{Dispatcher, EventPublisher, TaskGroup};
use crate::service::mailbox::AgentMailbox;

/// Agent 状态机的稳定订阅者标识。
pub const AGENT_ACTOR_SUBSCRIBER: SubscriberId = SubscriberId::new("theta.agent.actor");
/// LLM 请求处理器的稳定订阅者标识。
pub const LLM_REQUEST_HANDLER_SUBSCRIBER: SubscriberId =
    SubscriberId::new("theta.llm.request_handler");
/// 工具调用处理器的稳定订阅者标识。
pub const TOOL_CALL_HANDLER_SUBSCRIBER: SubscriberId = SubscriberId::new("theta.tool.call_handler");
/// 终端输出处理器的稳定订阅者标识。
pub const PRINT_OUTPUT_SUBSCRIBER: SubscriberId = SubscriberId::new("theta.output.print");

/// 创建包含当前所有可持久化事件的事件注册表。
pub fn event_registry() -> EventRegistry {
    let mut registry = EventRegistry::new();
    registry
        .register::<UserInput>(USER_INPUT_KIND)
        .expect("register UserInput");
    registry
        .register::<LLMRequest>(LLM_REQUEST_KIND)
        .expect("register LLMRequest");
    registry
        .register::<LLMCompleted>(LLM_COMPLETED_KIND)
        .expect("register LLMCompleted");
    registry
        .register::<LLMFailed>(LLM_FAILED_KIND)
        .expect("register LLMFailed");
    registry
        .register::<ToolCallRequest>(TOOL_CALL_REQUEST_KIND)
        .expect("register ToolCallRequest");
    registry
        .register::<ToolCallResponse>(TOOL_CALL_RESPONSE_KIND)
        .expect("register ToolCallResponse");
    registry
        .register::<ToolCallFailed>(TOOL_CALL_FAILED_KIND)
        .expect("register ToolCallFailed");
    registry
}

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
