//! 应用生命周期与输入驱动。
//!
//! [`App`] 是组合根之上的生命周期 owner：负责启动运行时和后台组件、驱动
//! Producer、等待事件排空，并在退出时统一取消和 join 任务。

use std::sync::Arc;

use crate::adapters::output::print::PrintOutput;
use crate::application::agent_actor::AgentActor;
use crate::application::handlers::llm_request::LlmRequestHandler;
use crate::application::handlers::tool_call::ToolCallHandler;
use crate::bootstrap;
use crate::domain::conversation::ChatModel;
use crate::domain::events::agent::{ContextEvent, LLMRequest, ToolCallRequest};
use crate::messaging::{EventError, Producer};
use crate::runtime::{DispatchStats, Dispatcher, TaskGroup, TaskGroupReport};
use crate::service::llm::LlmService;

/// 应用启动错误。
#[derive(Debug)]
pub enum AppError {
    /// LLM 配置或客户端初始化失败。
    LlmInitialization(String),
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LlmInitialization(message) => {
                write!(f, "failed to initialize LLM service: {message}")
            }
        }
    }
}

impl std::error::Error for AppError {}

/// 一次 [`App::run`] 调用的汇总结果。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunReport {
    /// 生产者产出并成功入队的事件数。
    pub events: usize,
    /// 本次运行期间消费者成功处理的次数。
    pub delivered: u64,
    /// 本次运行期间产生的死信数。
    pub dead_lettered: u64,
}

/// 应用生命周期 owner。
pub struct App {
    dispatcher: Dispatcher,
    tasks: TaskGroup,
}

impl App {
    /// 读取全局配置并启动应用。
    pub fn start() -> Result<Self, AppError> {
        let llm =
            LlmService::new().map_err(|error| AppError::LlmInitialization(error.to_string()))?;
        Ok(Self::new(Arc::new(llm)))
    }

    /// 使用外部构造的模型契约启动应用。
    pub fn new(llm: Arc<dyn ChatModel>) -> Self {
        let tasks = TaskGroup::new();
        let dispatcher = bootstrap::dispatcher_with_tasks(tasks.clone());
        let mailbox =
            bootstrap::in_memory_mailbox_with_tasks(dispatcher.publisher(), tasks.clone());
        let actor = Arc::new(AgentActor::new(mailbox));

        dispatcher
            .subscribe::<ContextEvent, _>(bootstrap::AGENT_ACTOR_SUBSCRIBER, Arc::clone(&actor));
        dispatcher.subscribe::<LLMRequest, _>(
            bootstrap::LLM_REQUEST_HANDLER_SUBSCRIBER,
            LlmRequestHandler::new(Arc::new(dispatcher.publisher()), llm),
        );
        dispatcher
            .subscribe::<ContextEvent, _>(bootstrap::PRINT_OUTPUT_SUBSCRIBER, PrintOutput::new());
        dispatcher.subscribe::<ToolCallRequest, _>(
            bootstrap::TOOL_CALL_HANDLER_SUBSCRIBER,
            ToolCallHandler::new(Arc::new(dispatcher.publisher())),
        );

        Self { dispatcher, tasks }
    }

    /// 拉取生产者事件并发布，生产结束后等待队列排空。
    ///
    /// 返回的统计是本次调用期间的增量。生产者如果是阻塞实现（例如同步读取
    /// stdin），应在 `next` 内部使用 `tokio::task::spawn_blocking`，否则会占住
    /// runtime 工作线程。
    pub async fn run<P>(&self, mut producer: P) -> Result<RunReport, EventError>
    where
        P: Producer,
    {
        let before = self.dispatcher.stats();
        let mut events = 0;

        loop {
            let next = match producer.next().await {
                Ok(next) => next,
                Err(source) => {
                    // 生产者失败不应让已经入队的事件丢失。
                    self.dispatcher.flush().await;
                    return Err(EventError::Producer {
                        producer: producer.name(),
                        source,
                    });
                }
            };

            let Some(event) = next else {
                break;
            };

            self.dispatcher
                .publish_shared(event)
                .await
                .map_err(|_| EventError::BusClosed)?;
            events += 1;
        }

        self.dispatcher.flush().await;
        let after = self.dispatcher.stats();

        Ok(RunReport {
            events,
            delivered: after.delivered.saturating_sub(before.delivered),
            dead_lettered: after.dead_lettered.saturating_sub(before.dead_lettered),
        })
    }

    /// 获取分发器，供 CLI 读取死信或统计。
    pub fn dispatcher(&self) -> &Dispatcher {
        &self.dispatcher
    }

    /// 获取当前统计快照。
    pub fn stats(&self) -> DispatchStats {
        self.dispatcher.stats()
    }

    /// 取消并等待所有由应用登记的后台任务。
    pub async fn shutdown(self) -> TaskGroupReport {
        self.tasks.cancel_and_join().await
    }
}
