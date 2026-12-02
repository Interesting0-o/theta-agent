//! LLM 请求处理器。

use std::sync::Arc;

use crate::domain::events::agent::{ContextEvent, LLMCompleted, LLMFailed, LLMRequest};
use crate::messaging::{BoxError, Consumer, EventEnvelope, Publisher};
use crate::service::llm::LlmService;

/// 无状态的 LLM 请求处理器：消费请求，调用服务，发布完成事件。
pub struct LlmRequestHandler {
    llm: LlmService,
    publisher: Arc<dyn Publisher>,
}

impl LlmRequestHandler {
    /// 用外部装配好的 LLM 服务和发布端口创建处理器。
    ///
    /// 上下文校验、超时和重试等策略由 [`LlmService`] 承担，处理器只负责
    /// 事件转换和发布。
    pub fn new(publisher: Arc<dyn Publisher>, llm: LlmService) -> Self {
        Self { llm, publisher }
    }
}

#[async_trait::async_trait]
impl Consumer<LLMRequest> for LlmRequestHandler {
    async fn consume(
        &self,
        event: Arc<LLMRequest>,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        let result = match self.llm.complete(event.request.clone()).await {
            Ok(response) => ContextEvent::LLMCompleted(LLMCompleted {
                response: Box::new(response),
            }),
            Err(error) => ContextEvent::LLMFailed(LLMFailed {
                error: error.to_string(),
            }),
        };

        self.publisher.publish(envelope.reply(result)).await?;
        Ok(())
    }
}
