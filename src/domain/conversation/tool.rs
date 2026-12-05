//! 工具调用、工具结果与工具声明。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::error::ConversationError;
use super::options::CacheControl;
use super::provider::ToolProviderHints;

/// 模型发起的工具调用。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    /// 稳定的调用 ID，工具结果必须引用同一个 ID。
    call_id: String,
    /// 工具名称。
    name: String,
    /// 已解析的参数。
    arguments: Value,
    /// 需要同源回放的 thought signatures。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thought_signatures: Option<Vec<String>>,
}

impl ToolCall {
    /// 创建工具调用。
    pub fn new(
        call_id: impl Into<String>,
        name: impl Into<String>,
        arguments: Value,
    ) -> Result<Self, ConversationError> {
        let call_id = call_id.into();
        let name = name.into();
        if call_id.trim().is_empty() {
            return Err(ConversationError::EmptyToolCallId);
        }
        if name.trim().is_empty() {
            return Err(ConversationError::EmptyToolName);
        }
        Ok(Self {
            call_id,
            name,
            arguments,
            thought_signatures: None,
        })
    }

    /// 附加 thought signatures。
    pub fn with_thought_signatures(mut self, signatures: Option<Vec<String>>) -> Self {
        self.thought_signatures = signatures;
        self
    }

    /// 稳定的调用 ID。
    pub fn call_id(&self) -> &str {
        &self.call_id
    }

    /// 工具名称。
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 已解析的参数。
    pub fn arguments(&self) -> &Value {
        &self.arguments
    }

    /// 同源回放的 thought signatures。
    pub fn thought_signatures(&self) -> Option<&[String]> {
        self.thought_signatures.as_deref()
    }
}
/// 工具结果状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolResultStatus {
    /// 工具成功完成。
    Success,
    /// 工具执行失败、参数错误或内部错误。
    Error,
    /// 审批或策略拒绝，工具未执行。
    Denied,
    /// 用户或系统取消。
    Cancelled,
    /// 工具执行超时。
    TimedOut,
    /// 恢复时无法确认执行结果。
    Unknown,
}

/// 工具调用结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    /// 对应的工具调用 ID。
    call_id: String,
    /// 可选工具名称，部分 provider 需要。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// 工具输出或错误文本。
    content: String,
    /// 结果状态。
    status: ToolResultStatus,
}

impl ToolResult {
    /// 使用显式字段创建结果。
    pub fn new(
        call_id: impl Into<String>,
        name: Option<String>,
        content: impl Into<String>,
        status: ToolResultStatus,
    ) -> Result<Self, ConversationError> {
        let call_id = call_id.into();
        if call_id.trim().is_empty() {
            return Err(ConversationError::EmptyToolCallId);
        }
        Ok(Self {
            call_id,
            name,
            content: content.into(),
            status,
        })
    }

    /// 创建成功结果。
    pub fn success(call: &ToolCall, content: impl Into<String>) -> Self {
        Self::from_call(call, content, ToolResultStatus::Success)
    }

    /// 创建失败结果。
    pub fn failure(call: &ToolCall, content: impl Into<String>) -> Self {
        Self::from_call(call, content, ToolResultStatus::Error)
    }

    /// 创建审批/策略拒绝结果。
    pub fn denied(call: &ToolCall, content: impl Into<String>) -> Self {
        Self::from_call(call, content, ToolResultStatus::Denied)
    }

    /// 创建取消结果。
    pub fn cancelled(call: &ToolCall, content: impl Into<String>) -> Self {
        Self::from_call(call, content, ToolResultStatus::Cancelled)
    }

    /// 创建超时结果。
    pub fn timed_out(call: &ToolCall, content: impl Into<String>) -> Self {
        Self::from_call(call, content, ToolResultStatus::TimedOut)
    }

    /// 创建 Unknown 结果。
    pub fn unknown(call: &ToolCall, content: impl Into<String>) -> Self {
        Self::from_call(call, content, ToolResultStatus::Unknown)
    }

    fn from_call(call: &ToolCall, content: impl Into<String>, status: ToolResultStatus) -> Self {
        Self {
            call_id: call.call_id().to_string(),
            name: Some(call.name().to_string()),
            content: content.into(),
            status,
        }
    }

    /// 对应的工具调用 ID。
    pub fn call_id(&self) -> &str {
        &self.call_id
    }

    /// 可选工具名称。
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// 工具输出或错误文本。
    pub fn content(&self) -> &str {
        &self.content
    }

    /// 结果状态。
    pub fn status(&self) -> ToolResultStatus {
        self.status
    }
}
/// 工具声明。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    /// 工具名称。
    name: ToolName,
    /// 工具描述。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    /// 参数 JSON Schema。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    schema: Option<Value>,
    /// 是否启用严格 schema 校验。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    strict: Option<bool>,
    /// provider 专有工具元数据。
    #[serde(default, flatten)]
    provider: ToolProviderHints,
}

impl ToolSpec {
    /// 校验名称并创建空工具声明。
    pub fn try_new(name: ToolName) -> Result<Self, ConversationError> {
        if let ToolName::Custom(name) = &name
            && name.trim().is_empty()
        {
            return Err(ConversationError::EmptyToolName);
        }
        Ok(Self {
            name,
            description: None,
            schema: None,
            strict: None,
            provider: ToolProviderHints::default(),
        })
    }

    /// 设置工具描述。
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// 设置参数 JSON Schema。
    pub fn with_schema(mut self, schema: Value) -> Self {
        self.schema = Some(schema);
        self
    }

    /// 设置 provider-native freeform 工具格式。
    pub fn with_custom_format(mut self, custom_format: Value) -> Self {
        self.provider = self.provider.with_custom_format(custom_format);
        self
    }

    /// 设置严格 schema 校验。
    pub fn with_strict(mut self, strict: bool) -> Self {
        self.strict = Some(strict);
        self
    }

    /// 设置 provider 特有工具配置。
    pub fn with_provider_config(mut self, provider_config: Value) -> Self {
        self.provider = self.provider.with_provider_config(provider_config);
        self
    }

    /// 设置 prompt cache 控制。
    pub fn with_cache_control(mut self, cache_control: CacheControl) -> Self {
        self.provider = self.provider.with_cache_control(cache_control);
        self
    }

    /// 设置 Anthropic fine-grained tool streaming。
    pub fn with_eager_input_streaming(mut self, eager: bool) -> Self {
        self.provider = self.provider.with_eager_input_streaming(eager);
        self
    }

    /// 工具名称。
    pub fn name(&self) -> &ToolName {
        &self.name
    }

    /// 工具描述。
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// 参数 JSON Schema。
    pub fn schema(&self) -> Option<&Value> {
        self.schema.as_ref()
    }

    /// provider-native freeform 工具格式。
    pub(crate) fn custom_format(&self) -> Option<&Value> {
        self.provider.custom_format()
    }

    /// 是否启用严格 schema 校验。
    pub fn strict(&self) -> Option<bool> {
        self.strict
    }

    /// provider 特有工具配置。
    pub(crate) fn provider_config(&self) -> Option<&Value> {
        self.provider.provider_config()
    }

    /// prompt cache 控制。
    pub(crate) fn cache_control(&self) -> Option<CacheControl> {
        self.provider.cache_control()
    }

    /// Anthropic fine-grained tool streaming。
    pub(crate) fn eager_input_streaming(&self) -> Option<bool> {
        self.provider.eager_input_streaming()
    }
}

/// 工具名称。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum ToolName {
    /// provider 内置 web search。
    WebSearch,
    /// 自定义工具。
    Custom(String),
}

impl std::fmt::Display for ToolName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WebSearch => f.write_str("web_search"),
            Self::Custom(name) => f.write_str(name),
        }
    }
}
