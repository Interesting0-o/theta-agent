use std::sync::Arc;

use crate::core::dispatcher::EventPublisher;
use crate::domain::agent::events::{ContextEvent, LLMCompleted, LLMRequest};
use crate::domain::agent::validator::ContextValidator;
use crate::domain::consumer::Consumer;
use crate::domain::event::{BoxError, EventEnvelope};
use crate::domain::llm::ChatModel;

/// 无状态的 LLM 节点：消费请求，调用模型，发布完成事件。
pub struct LLMNode {
    chat_model: Arc<dyn ChatModel>,
    event_publisher: EventPublisher,
}

impl LLMNode {
    /// 用外部提供的模型端口创建节点。
    ///
    /// provider 的具体实现由 composition root 装配，节点不读取配置；
    /// 厂商协议由注入的 [`ChatModel`] 承担，节点只负责校验和事件发布。
    pub fn with_model(event_publisher: EventPublisher, chat_model: Arc<dyn ChatModel>) -> Self {
        Self {
            chat_model,
            event_publisher,
        }
    }
}

#[async_trait::async_trait]
impl Consumer<LLMRequest> for LLMNode {
    async fn consume(
        &self,
        event: Arc<LLMRequest>,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        ContextValidator.validate(&event.request.messages)?;
        let response = self.chat_model.complete(event.request.clone()).await?;

        let completed = envelope.reply(ContextEvent::LLMCompleted(LLMCompleted { response }));
        self.event_publisher.publish(completed).await?;
        Ok(())
    }
}
