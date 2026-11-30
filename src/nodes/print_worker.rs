use std::sync::Arc;

use crate::domain::agent::events::ContextEvent;
use crate::domain::consumer::Consumer;
use crate::domain::event::{BoxError, EventEnvelope};

/// 把 LLM 完成事件输出到标准输出的下游消费者。
#[derive(Default)]
pub struct PrintWorker;

impl PrintWorker {
    /// 创建输出节点。
    pub fn new() -> Self {
        Self
    }
}

#[async_trait::async_trait]
impl Consumer<ContextEvent> for PrintWorker {
    async fn consume(
        &self,
        event: Arc<ContextEvent>,
        _envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        if let ContextEvent::LLMCompleted(event) = event.as_ref() {
            for text in event.response.content.texts() {
                println!("[Agent]:\n{text}\n");
            }
        }
        Ok(())
    }
}
