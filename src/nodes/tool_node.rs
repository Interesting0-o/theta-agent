use std::sync::Arc;

use genai::chat::ToolResponse;

use crate::core::dispatcher::EventPublisher;
use crate::domain::agent::events::{ContextEvent, ToolCallRequest, ToolCallResponse};
use crate::domain::consumer::Consumer;
use crate::domain::event::{BoxError, EventEnvelope};

/// 消费 LLM 的工具调用，执行后发布汇总结果。
pub struct ToolNode {
    event_publisher: EventPublisher,
}

impl ToolNode {
    /// 注入用于回发结果的事件总线句柄。
    pub fn new(event_publisher: EventPublisher) -> Self {
        Self { event_publisher }
    }
}

#[async_trait::async_trait]
impl Consumer<ToolCallRequest> for ToolNode {
    async fn consume(
        &self,
        event: Arc<ToolCallRequest>,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        let results: Vec<ToolResponse> = event
            .calls
            .iter()
            .map(|call| ToolResponse::from_tool_call(call, "tool execution not implemented"))
            .collect();

        let response = envelope.reply(ContextEvent::ToolCallResponse(ToolCallResponse { results }));
        self.event_publisher.publish(response).await?;
        Ok(())
    }
}
