//! 与厂商无关的会话中间表示。
//!
//! 该模块是 theta 持久化和事件使用的会话事实来源。厂商 SDK 类型只能出现在
//! `infrastructure::genai` 的映射层，不能进入这里。
//!
//! 消息按角色分型：角色只允许自己合法的内容类型，非法组合无法构造。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 当前会话 IR 的 serde 版本。
pub const CONVERSATION_IR_VERSION: u32 = 1;

/// 会话消息角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// 系统指令。
    System,
    /// 用户输入。
    User,
    /// 模型输出。
    Assistant,
    /// 工具结果。
    Tool,
}

impl Role {
    /// 返回稳定的角色字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Tool => "tool",
        }
    }
}

/// 一条会话消息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Message {
    /// 系统指令。
    System(SystemMessage),
    /// 用户输入。
    User(UserMessage),
    /// 模型输出。
    Assistant(AssistantMessage),
    /// 工具结果。
    Tool(ToolMessage),
}

impl From<ToolCall> for Message {
    fn from(value: ToolCall) -> Self {
        Self::Assistant(AssistantMessage::from_tool_calls(vec![value]))
    }
}

impl From<Vec<ToolCall>> for Message {
    fn from(value: Vec<ToolCall>) -> Self {
        Self::Assistant(AssistantMessage::from_tool_calls(value))
    }
}

impl From<ToolResult> for Message {
    fn from(value: ToolResult) -> Self {
        Self::Tool(ToolMessage::from_result(value))
    }
}

impl From<Vec<ToolResult>> for Message {
    fn from(value: Vec<ToolResult>) -> Self {
        Self::Tool(ToolMessage::new(value))
    }
}

impl Message {
    /// 创建 system 消息。
    pub fn system(text: impl Into<String>) -> Self {
        Self::System(SystemMessage::new(text))
    }

    /// 创建只包含一条文本的 user 消息。
    pub fn user(text: impl Into<String>) -> Self {
        Self::User(UserMessage::from_text(text))
    }

    /// 使用 user 内容块创建消息。
    pub fn user_parts(parts: Vec<UserPart>) -> Self {
        Self::User(UserMessage::new(parts))
    }

    /// 使用 assistant 消息创建消息。
    pub fn assistant(message: AssistantMessage) -> Self {
        Self::Assistant(message)
    }

    /// 创建只包含一个工具结果的 tool 消息。
    pub fn tool(result: ToolResult) -> Self {
        Self::Tool(ToolMessage::from_result(result))
    }

    /// 使用多个工具结果创建 tool 消息。
    pub fn tool_batch(results: Vec<ToolResult>) -> Self {
        Self::Tool(ToolMessage::new(results))
    }

    /// 当前消息角色。
    pub fn role(&self) -> Role {
        match self {
            Self::System(_) => Role::System,
            Self::User(_) => Role::User,
            Self::Assistant(_) => Role::Assistant,
            Self::Tool(_) => Role::Tool,
        }
    }

    /// 附加消息选项。
    pub fn with_options(mut self, options: impl Into<MessageOptions>) -> Self {
        let options = Some(options.into());
        match &mut self {
            Self::System(message) => message.options = options,
            Self::User(message) => message.options = options,
            Self::Assistant(message) => message.options = options,
            Self::Tool(message) => message.options = options,
        }
        self
    }

    /// 收集当前消息中所有可读文本。
    pub fn texts(&self) -> Vec<&str> {
        match self {
            Self::System(message) => vec![message.text.as_str()],
            Self::User(message) => message.texts(),
            Self::Assistant(message) => message.texts(),
            Self::Tool(_) => Vec::new(),
        }
    }

    /// 返回第一个可读文本。
    pub fn first_text(&self) -> Option<&str> {
        self.texts().into_iter().next()
    }

    /// 收集所有工具调用。
    pub fn tool_calls(&self) -> Vec<&ToolCall> {
        match self {
            Self::Assistant(message) => message.tool_calls(),
            _ => Vec::new(),
        }
    }

    /// 收集所有工具结果。
    pub fn tool_results(&self) -> Vec<&ToolResult> {
        match self {
            Self::Tool(message) => message.results.iter().collect(),
            _ => Vec::new(),
        }
    }
}

/// 系统指令消息。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SystemMessage {
    /// 系统文本。
    pub text: String,
    /// 可选的 provider-neutral 消息选项。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<MessageOptions>,
}

impl SystemMessage {
    /// 创建系统消息。
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            options: None,
        }
    }
}

/// 用户消息。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UserMessage {
    /// 有序用户内容块。
    pub parts: Vec<UserPart>,
    /// 可选的 provider-neutral 消息选项。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<MessageOptions>,
}

impl UserMessage {
    /// 使用内容块创建用户消息。
    pub fn new(parts: Vec<UserPart>) -> Self {
        Self {
            parts,
            options: None,
        }
    }

    /// 创建只包含一条文本的用户消息。
    pub fn from_text(text: impl Into<String>) -> Self {
        Self::new(vec![UserPart::Text(text.into())])
    }

    /// 当前是否没有内容块。
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// 收集所有文本块。
    pub fn texts(&self) -> Vec<&str> {
        self.parts
            .iter()
            .filter_map(|part| match part {
                UserPart::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// 返回第一个文本块。
    pub fn first_text(&self) -> Option<&str> {
        self.texts().into_iter().next()
    }
}

/// 模型输出消息。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AssistantMessage {
    /// 有序 assistant 内容块。
    pub parts: Vec<AssistantPart>,
    /// 可选的 provider-neutral 消息选项。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<MessageOptions>,
}

impl AssistantMessage {
    /// 使用内容块创建 assistant 消息。
    pub fn new(parts: Vec<AssistantPart>) -> Self {
        Self {
            parts,
            options: None,
        }
    }

    /// 创建只包含一条文本的 assistant 消息。
    pub fn from_text(text: impl Into<String>) -> Self {
        Self::new(vec![AssistantPart::Text(text.into())])
    }

    /// 使用工具调用创建 assistant 消息。
    pub fn from_tool_calls(calls: Vec<ToolCall>) -> Self {
        Self::new(
            calls
                .into_iter()
                .map(AssistantPart::ToolCall)
                .collect::<Vec<_>>(),
        )
    }

    /// 当前是否没有内容块。
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// 收集所有文本块。
    pub fn texts(&self) -> Vec<&str> {
        self.parts
            .iter()
            .filter_map(|part| match part {
                AssistantPart::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// 返回第一个文本块。
    pub fn first_text(&self) -> Option<&str> {
        self.texts().into_iter().next()
    }

    /// 收集所有工具调用。
    pub fn tool_calls(&self) -> Vec<&ToolCall> {
        self.parts
            .iter()
            .filter_map(|part| match part {
                AssistantPart::ToolCall(call) => Some(call),
                _ => None,
            })
            .collect()
    }

    /// 返回第一个推理内容块。
    pub fn reasoning(&self) -> Option<&str> {
        self.parts.iter().find_map(|part| match part {
            AssistantPart::Reasoning(reasoning) => Some(reasoning.as_str()),
            _ => None,
        })
    }

    /// 是否包含推理内容块。
    pub fn has_reasoning(&self) -> bool {
        self.parts
            .iter()
            .any(|part| matches!(part, AssistantPart::Reasoning(_)))
    }
}

/// 工具结果消息。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolMessage {
    /// 有序工具结果。
    pub results: Vec<ToolResult>,
    /// 可选的 provider-neutral 消息选项。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<MessageOptions>,
}

impl ToolMessage {
    /// 使用工具结果创建消息。
    pub fn new(results: Vec<ToolResult>) -> Self {
        Self {
            results,
            options: None,
        }
    }

    /// 创建只包含一个工具结果的消息。
    pub fn from_result(result: ToolResult) -> Self {
        Self::new(vec![result])
    }

    /// 当前是否没有工具结果。
    pub fn is_empty(&self) -> bool {
        self.results.is_empty()
    }
}

/// 用户消息中的内容块。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum UserPart {
    /// 普通文本。
    Text(String),
    /// 二进制内容。
    Binary(Binary),
    /// 无法归一化的 provider 内容，仅原样透传。
    Provider(ProviderPart),
}

/// assistant 消息中的内容块。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum AssistantPart {
    /// 普通文本。
    Text(String),
    /// 可读推理内容。
    Reasoning(String),
    /// 需要原样回放的 thought signature。
    ThoughtSignature(String),
    /// 模型发起的工具调用。
    ToolCall(ToolCall),
    /// 无法归一化的 provider 内容，仅原样透传。
    Provider(ProviderPart),
}

/// 二进制内容。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binary {
    /// MIME 类型，例如 `image/png`。
    pub content_type: String,
    /// 二进制来源。
    pub source: BinarySource,
    /// 可选文件名。
    pub name: Option<String>,
}

impl Binary {
    /// 使用 base64 内容创建。
    pub fn from_base64(
        content_type: impl Into<String>,
        data: impl Into<String>,
        name: Option<String>,
    ) -> Self {
        Self {
            content_type: content_type.into(),
            source: BinarySource::Base64(data.into()),
            name,
        }
    }

    /// 使用 URL 创建。
    pub fn from_url(
        content_type: impl Into<String>,
        url: impl Into<String>,
        name: Option<String>,
    ) -> Self {
        Self {
            content_type: content_type.into(),
            source: BinarySource::Url(url.into()),
            name,
        }
    }
}

/// 二进制内容来源。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum BinarySource {
    /// 远程 URL。
    Url(String),
    /// base64 编码数据。
    Base64(String),
}

/// 模型发起的工具调用。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    /// 稳定的调用 ID，工具结果必须引用同一个 ID。
    pub call_id: String,
    /// 工具名称。
    pub name: String,
    /// 已解析的参数。
    pub arguments: Value,
    /// 需要同源回放的 thought signatures。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thought_signatures: Option<Vec<String>>,
}

impl ToolCall {
    /// 创建工具调用。
    pub fn new(call_id: impl Into<String>, name: impl Into<String>, arguments: Value) -> Self {
        Self {
            call_id: call_id.into(),
            name: name.into(),
            arguments,
            thought_signatures: None,
        }
    }

    /// 附加 thought signatures。
    pub fn with_thought_signatures(mut self, signatures: Option<Vec<String>>) -> Self {
        self.thought_signatures = signatures;
        self
    }
}

/// 工具结果状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolResultStatus {
    /// 工具成功完成。
    Success,
    /// 工具执行失败、超时或被拒绝。
    Error,
}

/// 工具调用结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    /// 对应的工具调用 ID。
    pub call_id: String,
    /// 可选工具名称，部分 provider 需要。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// 工具输出或错误文本。
    pub content: String,
    /// 结果状态。
    pub status: ToolResultStatus,
}

impl ToolResult {
    /// 使用显式字段创建结果。
    pub fn new(
        call_id: impl Into<String>,
        name: Option<String>,
        content: impl Into<String>,
        status: ToolResultStatus,
    ) -> Self {
        Self {
            call_id: call_id.into(),
            name,
            content: content.into(),
            status,
        }
    }

    /// 创建成功结果。
    pub fn success(call: &ToolCall, content: impl Into<String>) -> Self {
        Self::new(
            call.call_id.clone(),
            Some(call.name.clone()),
            content,
            ToolResultStatus::Success,
        )
    }

    /// 创建失败结果。
    pub fn failure(call: &ToolCall, content: impl Into<String>) -> Self {
        Self::new(
            call.call_id.clone(),
            Some(call.name.clone()),
            content,
            ToolResultStatus::Error,
        )
    }
}

/// 无法归一化的 provider 内容。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderPart {
    /// 产生该内容的 provider/adapter 标识。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// 产生该内容的模型名称。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// 原始结构化内容。
    pub data: Value,
}

/// 消息级选项。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageOptions {
    /// prompt cache 控制。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_control: Option<CacheControl>,
}

impl From<CacheControl> for MessageOptions {
    fn from(value: CacheControl) -> Self {
        Self {
            cache_control: Some(value),
        }
    }
}

/// provider-neutral prompt cache 策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheControl {
    /// 默认短期缓存。
    Ephemeral,
    /// memory cache。
    Memory,
    /// 显式 5 分钟缓存。
    Ephemeral5m,
    /// 1 小时缓存。
    Ephemeral1h,
    /// 24 小时缓存。
    Ephemeral24h,
}

/// 一次模型请求。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChatRequest {
    /// 有序会话消息，system 指令也是其中一条消息。
    #[serde(default)]
    pub messages: Vec<Message>,
    /// 本次请求可用的工具。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolSpec>,
    /// provider 服务端会话续接 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_response_id: Option<String>,
    /// 是否要求 provider 存储响应。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<bool>,
}

impl ChatRequest {
    /// 使用消息创建请求。
    pub fn new(messages: Vec<Message>) -> Self {
        Self {
            messages,
            ..Self::default()
        }
    }

    /// 创建只包含一条 user 消息的请求。
    pub fn from_user(content: impl Into<String>) -> Self {
        Self::new(vec![Message::user(content)])
    }

    /// 设置工具列表。
    pub fn with_tools(mut self, tools: Vec<ToolSpec>) -> Self {
        self.tools = tools;
        self
    }

    /// 设置服务端会话续接 ID。
    pub fn with_previous_response_id(mut self, response_id: impl Into<String>) -> Self {
        self.previous_response_id = Some(response_id.into());
        self
    }

    /// 设置是否存储响应。
    pub fn with_store(mut self, store: bool) -> Self {
        self.store = Some(store);
        self
    }
}

/// 工具声明。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    /// 工具名称。
    pub name: ToolName,
    /// 工具描述。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// 参数 JSON Schema。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<Value>,
    /// provider-native freeform 工具格式。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_format: Option<Value>,
    /// 是否启用严格 schema 校验。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
    /// provider 特有工具配置。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_config: Option<Value>,
    /// prompt cache 控制。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_control: Option<CacheControl>,
    /// Anthropic fine-grained tool streaming。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eager_input_streaming: Option<bool>,
}

impl ToolSpec {
    /// 使用名称创建空工具声明。
    pub fn new(name: ToolName) -> Self {
        Self {
            name,
            description: None,
            schema: None,
            custom_format: None,
            strict: None,
            provider_config: None,
            cache_control: None,
            eager_input_streaming: None,
        }
    }
}

/// 工具名称。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum ToolName {
    /// provider 内置 web search。
    WebSearch,
    /// 自定义工具。
    Custom(String),
}

/// 一次模型响应。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChatResponse {
    /// assistant 输出消息。
    pub message: AssistantMessage,
    /// 实际使用的模型。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelId>,
    /// provider 报告的模型。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_model: Option<ModelId>,
    /// 归一化结束原因。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<StopReason>,
    /// token 用量。
    #[serde(default)]
    pub usage: Usage,
    /// 原始响应体，仅用于排障和回放。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_body: Option<Value>,
    /// provider 服务端会话 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_id: Option<String>,
}

impl ChatResponse {
    /// 使用 assistant 消息创建响应。
    pub fn new(message: AssistantMessage) -> Self {
        Self {
            message,
            ..Self::default()
        }
    }

    /// 收集所有文本块。
    pub fn texts(&self) -> Vec<&str> {
        self.message.texts()
    }

    /// 收集所有工具调用。
    pub fn tool_calls(&self) -> Vec<&ToolCall> {
        self.message.tool_calls()
    }

    /// 是否包含推理内容块。
    pub fn has_reasoning(&self) -> bool {
        self.message.has_reasoning()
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

/// token 用量。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// 输入 token 数。
    #[serde(default)]
    pub prompt_tokens: Option<i32>,
    /// 输入 token 明细。
    #[serde(default)]
    pub prompt_tokens_details: Option<PromptTokensDetails>,
    /// 输出 token 数。
    #[serde(default)]
    pub completion_tokens: Option<i32>,
    /// 输出 token 明细。
    #[serde(default)]
    pub completion_tokens_details: Option<CompletionTokensDetails>,
    /// 总 token 数。
    #[serde(default)]
    pub total_tokens: Option<i32>,
}

/// 输入 token 明细。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptTokensDetails {
    /// 写入缓存的 token。
    #[serde(default)]
    pub cache_creation_tokens: Option<i32>,
    /// 按 TTL 拆分的缓存写入 token。
    #[serde(default)]
    pub cache_creation_details: Option<CacheCreationDetails>,
    /// 读取缓存的 token。
    #[serde(default)]
    pub cached_tokens: Option<i32>,
    /// 音频输入 token。
    #[serde(default)]
    pub audio_tokens: Option<i32>,
}

/// 缓存写入 token 明细。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheCreationDetails {
    /// 5 分钟缓存写入。
    #[serde(default)]
    pub ephemeral_5m_tokens: Option<i32>,
    /// 1 小时缓存写入。
    #[serde(default)]
    pub ephemeral_1h_tokens: Option<i32>,
}

/// 输出 token 明细。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionTokensDetails {
    /// 被接受的预测 token。
    #[serde(default)]
    pub accepted_prediction_tokens: Option<i32>,
    /// 被拒绝的预测 token。
    #[serde(default)]
    pub rejected_prediction_tokens: Option<i32>,
    /// 推理 token。
    #[serde(default)]
    pub reasoning_tokens: Option<i32>,
    /// 音频输出 token。
    #[serde(default)]
    pub audio_tokens: Option<i32>,
}
