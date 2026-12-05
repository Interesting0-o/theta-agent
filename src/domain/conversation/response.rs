//! 一次模型响应及归一化结束原因。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::error::ConversationError;
use super::message::AssistantMessage;
use super::provider::ProviderResponseHints;
use super::tool::ToolCall;
use super::transaction::ToolCallBatch;
use super::turn::ModelTurn;
use super::usage::Usage;

/// 一次模型响应。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatResponse {
    /// assistant 输出消息；空响应或内容过滤时可能没有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message: Option<AssistantMessage>,
    /// 实际使用的模型。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<ModelId>,
    /// provider 报告的模型。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider_model: Option<ModelId>,
    /// 归一化结束原因。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stop_reason: Option<StopReason>,
    /// token 用量。
    #[serde(default)]
    usage: Usage,
    /// provider 专有响应元数据。
    #[serde(default, flatten)]
    provider: ProviderResponseHints,
}

impl ChatResponse {
    /// 使用 assistant 消息创建响应。
    pub fn new(message: AssistantMessage) -> Self {
        Self::from_output(Some(message))
    }

    /// 创建没有 assistant 输出的空响应。
    pub fn empty() -> Self {
        Self::from_output(None)
    }

    pub(crate) fn from_output(message: Option<AssistantMessage>) -> Self {
        Self {
            message,
            model: None,
            provider_model: None,
            stop_reason: None,
            usage: Usage::default(),
            provider: ProviderResponseHints::default(),
        }
    }

    /// 设置实际使用的模型。
    pub fn with_model(mut self, model: ModelId) -> Self {
        self.model = Some(model);
        self
    }

    /// 设置 provider 报告的模型。
    pub fn with_provider_model(mut self, provider_model: ModelId) -> Self {
        self.provider_model = Some(provider_model);
        self
    }

    /// 设置结束原因。
    pub fn with_stop_reason(mut self, stop_reason: StopReason) -> Self {
        self.stop_reason = Some(stop_reason);
        self
    }

    /// 设置 token 用量。
    pub fn with_usage(mut self, usage: Usage) -> Self {
        self.usage = usage;
        self
    }

    /// 设置原始响应体。
    pub(crate) fn with_raw_body(mut self, raw_body: Value) -> Self {
        self.provider = self.provider.with_raw_body(raw_body);
        self
    }

    /// 设置 provider 服务端会话 ID。
    pub(crate) fn with_response_id(mut self, response_id: impl Into<String>) -> Self {
        self.provider = self.provider.with_response_id(response_id);
        self
    }

    /// assistant 输出消息。
    pub fn message(&self) -> Option<&AssistantMessage> {
        self.message.as_ref()
    }

    /// 消费响应并返回 assistant 消息。
    pub fn into_message(self) -> Option<AssistantMessage> {
        self.message
    }

    /// 实际使用的模型。
    pub fn model(&self) -> Option<&ModelId> {
        self.model.as_ref()
    }

    /// provider 报告的模型。
    pub fn provider_model(&self) -> Option<&ModelId> {
        self.provider_model.as_ref()
    }

    /// 归一化结束原因。
    pub fn stop_reason(&self) -> Option<&StopReason> {
        self.stop_reason.as_ref()
    }

    /// token 用量。
    pub fn usage(&self) -> &Usage {
        &self.usage
    }

    /// 原始响应体。
    pub(crate) fn raw_body(&self) -> Option<&Value> {
        self.provider.raw_body()
    }

    /// provider 服务端会话 ID。
    pub(crate) fn response_id(&self) -> Option<&str> {
        self.provider.response_id()
    }

    /// 收集所有文本块。
    pub fn texts(&self) -> Vec<&str> {
        self.message
            .as_ref()
            .map(AssistantMessage::texts)
            .unwrap_or_default()
    }

    /// 收集所有工具调用。
    pub fn tool_calls(&self) -> Vec<&ToolCall> {
        self.message
            .as_ref()
            .map(AssistantMessage::tool_calls)
            .unwrap_or_default()
    }

    /// 是否包含推理内容块。
    pub fn has_reasoning(&self) -> bool {
        self.message
            .as_ref()
            .is_some_and(AssistantMessage::has_reasoning)
    }

    /// 归一化为一次模型 turn。
    pub fn into_turn(self) -> Result<ModelTurn, ConversationError> {
        let calls = match self.message.as_ref() {
            Some(message) => {
                ToolCallBatch::try_new(message.tool_calls().into_iter().cloned().collect())?
            }
            None => ToolCallBatch::empty(),
        };
        Ok(ModelTurn::new(
            self.message,
            calls,
            self.stop_reason,
            self.usage,
            self.model,
            self.provider_model,
        ))
    }
}

/// provider 与模型标识。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelId {
    /// provider/adapter 标识。
    pub provider: String,
    /// 模型名称。
    pub model: String,
}

/// 归一化结束原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "raw", rename_all = "snake_case")]
pub enum StopReason {
    /// 自然结束。
    Completed(String),
    /// 达到 token 上限。
    MaxTokens(String),
    /// 模型请求工具调用。
    ToolCall(String),
    /// 内容被安全策略过滤。
    ContentFilter(String),
    /// 命中调用方 stop sequence。
    StopSequence(String),
    /// 其他 provider 原因。
    Other(String),
}

impl StopReason {
    /// 返回 provider 原始字符串。
    pub fn raw(&self) -> &str {
        match self {
            Self::Completed(raw)
            | Self::MaxTokens(raw)
            | Self::ToolCall(raw)
            | Self::ContentFilter(raw)
            | Self::StopSequence(raw)
            | Self::Other(raw) => raw,
        }
    }
}
