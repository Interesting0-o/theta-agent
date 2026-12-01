//! 终端输出适配器。

use std::sync::Arc;

use crate::domain::events::agent::ContextEvent;
use crate::messaging::{BoxError, Consumer, EventEnvelope};

/// 把 LLM 完成事件输出到标准输出的下游适配器。
#[derive(Default)]
pub struct PrintOutput;

impl PrintOutput {
    /// 创建终端输出适配器。
    pub fn new() -> Self {
        Self
    }
}

#[async_trait::async_trait]
impl Consumer<ContextEvent> for PrintOutput {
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
