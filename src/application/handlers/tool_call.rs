//! 工具调用处理器。

use std::sync::Arc;

use genai::chat::ToolResponse;

use crate::domain::events::agent::{ContextEvent, ToolCallRequest, ToolCallResponse};
use crate::messaging::{BoxError, Consumer, EventEnvelope, Publisher};

/// 消费工具调用请求，执行后发布汇总结果。
///
/// 当前只是占位实现；真实工具执行应下沉到 `ToolService`。
pub struct ToolCallHandler {
    publisher: Arc<dyn Publisher>,
}

impl ToolCallHandler {
    /// 注入用于回发结果的发布端口。
    pub fn new(publisher: Arc<dyn Publisher>) -> Self {
        Self { publisher }
    }
}

#[async_trait::async_trait]
impl Consumer<ToolCallRequest> for ToolCallHandler {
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
        self.publisher.publish(response).await?;
        Ok(())
    }
}
