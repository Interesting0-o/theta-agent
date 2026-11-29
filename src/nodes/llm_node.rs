use crate::core::dispatcher::EventPublisher;
use crate::domain::agent::events::{ContextEvent, LLMCompleted, LLMRequest};
use crate::domain::consumer::Consumer;
use crate::domain::event::{BoxError, EventEnvelope};
use crate::domain::llm::LanguageModel;
use std::sync::Arc;

/// 无状态的 LLM 节点：消费请求，调用模型，发布完成事件。
pub struct LLMNode {
    llm_model: Arc<dyn LanguageModel>,
    event_publisher: EventPublisher,
}

impl LLMNode {
    /// 用外部提供的模型端口创建节点。
    ///
    /// provider 的具体实现由 composition root 装配，节点不读取配置，
    /// 也不依赖任何厂商 SDK。
    pub fn with_model(event_publisher: EventPublisher, llm_model: Arc<dyn LanguageModel>) -> Self {
        Self {
            llm_model,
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
        let response = self.llm_model.complete(&event.request).await?;

        let completed = envelope.reply(ContextEvent::LLMCompleted(LLMCompleted { response }));
        self.event_publisher.publish(completed).await?;
        Ok(())
    }
}
