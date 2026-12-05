//! 一次模型调用的语义结果。

use super::message::AssistantMessage;
use super::response::{ModelId, StopReason};
use super::transaction::ToolCallBatch;
use super::usage::Usage;

/// 一次模型调用归一化后的 turn。
#[derive(Debug, Clone, PartialEq)]
pub struct ModelTurn {
    assistant: Option<AssistantMessage>,
    calls: ToolCallBatch,
    stop_reason: Option<StopReason>,
    usage: Usage,
    model: Option<ModelId>,
    provider_model: Option<ModelId>,
}

impl ModelTurn {
    pub(crate) fn new(
        assistant: Option<AssistantMessage>,
        calls: ToolCallBatch,
        stop_reason: Option<StopReason>,
        usage: Usage,
        model: Option<ModelId>,
        provider_model: Option<ModelId>,
    ) -> Self {
        Self {
            assistant,
            calls,
            stop_reason,
            usage,
            model,
            provider_model,
        }
    }

    /// assistant 输出；空响应或内容过滤时可能没有。
    pub fn assistant(&self) -> Option<&AssistantMessage> {
        self.assistant.as_ref()
    }

    /// 本次 turn 的文本内容。
    pub fn texts(&self) -> Vec<&str> {
        self.assistant
            .as_ref()
            .map(AssistantMessage::texts)
            .unwrap_or_default()
    }

    /// 是否包含推理内容。
    pub fn has_reasoning(&self) -> bool {
        self.assistant
            .as_ref()
            .is_some_and(AssistantMessage::has_reasoning)
    }

    /// 本次 turn 发起的工具调用。
    pub fn tool_calls(&self) -> &ToolCallBatch {
        &self.calls
    }

    /// 是否需要执行工具后才能继续。
    pub fn requires_tool_execution(&self) -> bool {
        !self.calls.is_empty()
    }

    /// 是否是没有 assistant 输出的空 turn。
    pub fn is_empty(&self) -> bool {
        self.assistant.is_none()
    }

    /// 归一化结束原因。
    pub fn stop_reason(&self) -> Option<&StopReason> {
        self.stop_reason.as_ref()
    }

    /// token 用量。
    pub fn usage(&self) -> &Usage {
        &self.usage
    }

    /// 实际使用的模型。
    pub fn model(&self) -> Option<&ModelId> {
        self.model.as_ref()
    }

    /// provider 报告的模型。
    pub fn provider_model(&self) -> Option<&ModelId> {
        self.provider_model.as_ref()
    }

    /// 拆分为 assistant 输出与待执行工具调用。
    pub fn into_parts(self) -> (Option<AssistantMessage>, ToolCallBatch) {
        (self.assistant, self.calls)
    }
}
