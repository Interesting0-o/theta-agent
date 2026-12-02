//! 工具调用处理器。

use std::sync::Arc;

use async_trait::async_trait;

use crate::domain::conversation::{ToolCall, ToolResult};
use crate::domain::events::agent::{
    ContextEvent, ToolCallFailed, ToolCallRequest, ToolCallResponse,
};
use crate::messaging::{BoxError, Consumer, EventEnvelope, Publisher};

/// 单个工具的执行端口。
///
/// 当前只返回文本结果；真实实现可以在这里接入沙箱、超时、审批和副作用账本。
#[async_trait]
pub trait ToolExecutor: Send + Sync + 'static {
    /// 执行一次工具调用；返回内容会作为工具观测写回上下文。
    async fn execute(&self, call: &ToolCall) -> Result<String, BoxError>;
}

/// 尚未实现真实工具执行时的占位执行器。
struct UnimplementedToolExecutor;

#[async_trait]
impl ToolExecutor for UnimplementedToolExecutor {
    async fn execute(&self, _call: &ToolCall) -> Result<String, BoxError> {
        Ok("tool execution not implemented".to_string())
    }
}

/// 消费工具调用请求，执行后发布汇总结果或失败事件。
pub struct ToolCallHandler {
    publisher: Arc<dyn Publisher>,
    executor: Arc<dyn ToolExecutor>,
}

impl ToolCallHandler {
    /// 使用占位执行器创建处理器。
    pub fn new(publisher: Arc<dyn Publisher>) -> Self {
        Self::with_executor(publisher, Arc::new(UnimplementedToolExecutor))
    }

    /// 注入自定义执行器。
    pub fn with_executor(publisher: Arc<dyn Publisher>, executor: Arc<dyn ToolExecutor>) -> Self {
        Self {
            publisher,
            executor,
        }
    }
}

#[async_trait]
impl Consumer<ToolCallRequest> for ToolCallHandler {
    async fn consume(
        &self,
        event: Arc<ToolCallRequest>,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        let mut results = Vec::with_capacity(event.calls.len());
        for call in &event.calls {
            match self.executor.execute(call).await {
                Ok(content) => results.push(ToolResult::success(call, content)),
                Err(error) => {
                    let failed = ContextEvent::ToolCallFailed(ToolCallFailed {
                        calls: event.calls.clone(),
                        error: error.to_string(),
                    });
                    self.publisher.publish(envelope.reply(failed)).await?;
                    return Ok(());
                }
            }
        }

        let response = ContextEvent::ToolCallResponse(ToolCallResponse { results });
        self.publisher.publish(envelope.reply(response)).await?;
        Ok(())
    }
}
