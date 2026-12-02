//! 与厂商无关的会话中间表示。
//!
//! 该模块是 theta 持久化和事件使用的会话事实来源。厂商 SDK 类型只能出现在
//! `infrastructure::genai` 的映射层，不能进入这里。

use serde::{Deserialize, Serialize};
use serde_json::Value;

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

/// 一条会话消息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// 消息角色。
    pub role: Role,
    /// 有序内容块。
    pub content: MessageContent,
    /// 可选的 provider-neutral 消息选项。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<MessageOptions>,
}

impl From<ToolCall> for Message {
    fn from(value: ToolCall) -> Self {
        Self::assistant(MessageContent::from_tool_calls(vec![value]))
    }
}

impl From<Vec<ToolCall>> for Message {
    fn from(value: Vec<ToolCall>) -> Self {
        Self::assistant(MessageContent::from_tool_calls(value))
    }
}

impl From<ToolResult> for Message {
    fn from(value: ToolResult) -> Self {
        Self::tool(MessageContent::from_tool_results(vec![value]))
    }
}

impl From<Vec<ToolResult>> for Message {
    fn from(value: Vec<ToolResult>) -> Self {
        Self::tool(MessageContent::from_tool_results(value))
    }
}

impl Message {
    /// 使用角色和内容创建消息。
    pub fn new(role: Role, content: impl Into<MessageContent>) -> Self {
        Self {
            role,
            content: content.into(),
            options: None,
        }
    }

    /// 创建 system 消息。
    pub fn system(content: impl Into<MessageContent>) -> Self {
        Self::new(Role::System, content)
    }

    /// 创建 user 消息。
    pub fn user(content: impl Into<MessageContent>) -> Self {
        Self::new(Role::User, content)
    }

    /// 创建 assistant 消息。
    pub fn assistant(content: impl Into<MessageContent>) -> Self {
        Self::new(Role::Assistant, content)
    }

    /// 创建 tool 消息。
    pub fn tool(content: impl Into<MessageContent>) -> Self {
        Self::new(Role::Tool, content)
    }

    /// 附加消息选项。
    pub fn with_options(mut self, options: impl Into<MessageOptions>) -> Self {
        self.options = Some(options.into());
        self
    }

    /// 把可读推理内容追加为内容块。
    pub fn with_reasoning_content(mut self, reasoning: Option<String>) -> Self {
        if let Some(reasoning) = reasoning {
            self.content.push(ContentPart::Reasoning(reasoning));
        }
        self
    }
}

/// 消息内容容器。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MessageContent {
    parts: Vec<ContentPart>,
}

impl MessageContent {
    /// 创建只包含一个文本块的内容。
    pub fn from_text(text: impl Into<String>) -> Self {
        Self {
            parts: vec![ContentPart::Text(text.into())],
        }
    }

    /// 使用内容块创建。
    pub fn from_parts(parts: impl Into<Vec<ContentPart>>) -> Self {
        Self {
            parts: parts.into(),
        }
    }

    /// 使用工具调用创建 assistant 内容。
    pub fn from_tool_calls(calls: Vec<ToolCall>) -> Self {
        Self::from_parts(
            calls
                .into_iter()
                .map(ContentPart::ToolCall)
                .collect::<Vec<_>>(),
        )
    }

    /// 使用工具结果创建 tool 内容。
    pub fn from_tool_results(results: Vec<ToolResult>) -> Self {
        Self::from_parts(
            results
                .into_iter()
                .map(ContentPart::ToolResult)
                .collect::<Vec<_>>(),
        )
    }

    /// 追加一个内容块。
    pub fn push(&mut self, part: impl Into<ContentPart>) {
        self.parts.push(part.into());
    }

    /// 追加多个内容块。
    pub fn extend(&mut self, parts: impl IntoIterator<Item = ContentPart>) {
        self.parts.extend(parts);
    }

    /// 获取所有内容块。
    pub fn parts(&self) -> &[ContentPart] {
        &self.parts
    }

    /// 获取可变内容块。
    pub fn parts_mut(&mut self) -> &mut [ContentPart] {
        &mut self.parts
    }

    /// 消费并返回内容块。
    pub fn into_parts(self) -> Vec<ContentPart> {
        self.parts
    }

    /// 当前是否没有内容块。
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// 内容块数量。
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// 收集所有文本块。
    pub fn texts(&self) -> Vec<&str> {
        self.parts.iter().filter_map(ContentPart::as_text).collect()
    }

    /// 返回第一个文本块。
    pub fn first_text(&self) -> Option<&str> {
        self.parts.iter().find_map(ContentPart::as_text)
    }

    /// 收集所有工具调用。
    pub fn tool_calls(&self) -> Vec<&ToolCall> {
        self.parts
            .iter()
            .filter_map(ContentPart::as_tool_call)
            .collect()
    }

    /// 收集所有工具结果。
    pub fn tool_results(&self) -> Vec<&ToolResult> {
        self.parts
            .iter()
            .filter_map(ContentPart::as_tool_result)
            .collect()
    }

    /// 是否包含推理内容块。
    pub fn contains_reasoning_content(&self) -> bool {
        self.parts
            .iter()
            .any(|part| matches!(part, ContentPart::Reasoning(_)))
    }
}

impl From<&str> for MessageContent {
    fn from(value: &str) -> Self {
        Self::from_text(value)
    }
}

impl From<String> for MessageContent {
    fn from(value: String) -> Self {
        Self::from_text(value)
    }
}

impl From<ContentPart> for MessageContent {
    fn from(value: ContentPart) -> Self {
        Self::from_parts(vec![value])
    }
}

impl From<Vec<ContentPart>> for MessageContent {
    fn from(value: Vec<ContentPart>) -> Self {
        Self::from_parts(value)
    }
}

impl From<ToolCall> for MessageContent {
    fn from(value: ToolCall) -> Self {
        Self::from_tool_calls(vec![value])
    }
}

impl From<Vec<ToolCall>> for MessageContent {
    fn from(value: Vec<ToolCall>) -> Self {
        Self::from_tool_calls(value)
    }
}

impl From<ToolResult> for MessageContent {
    fn from(value: ToolResult) -> Self {
        Self::from_tool_results(vec![value])
    }
}

impl From<Vec<ToolResult>> for MessageContent {
    fn from(value: Vec<ToolResult>) -> Self {
        Self::from_tool_results(value)
    }
}

/// 单个内容块。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum ContentPart {
    /// 普通文本。
    Text(String),
    /// 二进制内容。
    Binary(Binary),
    /// 模型发起的工具调用。
    ToolCall(ToolCall),
    /// 工具结果。
    ToolResult(ToolResult),
    /// 可读推理内容。
    Reasoning(String),
    /// 需要原样回放的 thought signature。
    ThoughtSignature(String),
    /// 无法归一化的 provider 内容，仅原样透传。
    Provider(ProviderPart),
}

impl ContentPart {
    /// 如果是文本块，返回文本。
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// 如果是工具调用，返回调用。
    pub fn as_tool_call(&self) -> Option<&ToolCall> {
        match self {
            Self::ToolCall(call) => Some(call),
            _ => None,
        }
    }

    /// 如果是工具结果，返回结果。
    pub fn as_tool_result(&self) -> Option<&ToolResult> {
        match self {
            Self::ToolResult(result) => Some(result),
            _ => None,
        }
    }

    /// 如果是二进制内容，返回内容。
    pub fn as_binary(&self) -> Option<&Binary> {
        match self {
            Self::Binary(binary) => Some(binary),
            _ => None,
        }
    }

    /// 如果是推理内容，返回文本。
    pub fn as_reasoning(&self) -> Option<&str> {
        match self {
            Self::Reasoning(reasoning) => Some(reasoning),
            _ => None,
        }
    }

    /// 如果是 thought signature，返回签名。
    pub fn as_thought_signature(&self) -> Option<&str> {
        match self {
            Self::ThoughtSignature(signature) => Some(signature),
            _ => None,
        }
    }

    /// 如果是 provider opaque 内容，返回内容。
    pub fn as_provider(&self) -> Option<&ProviderPart> {
        match self {
            Self::Provider(part) => Some(part),
            _ => None,
        }
    }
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
    /// 顶层 system 指令。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// 有序会话消息。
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

    /// 创建只包含 system 指令的请求。
    pub fn from_system(system: impl Into<String>) -> Self {
        Self {
            system: Some(system.into()),
            ..Self::default()
        }
    }

    /// 创建只包含一条 user 消息的请求。
    pub fn from_user(content: impl Into<String>) -> Self {
        Self::new(vec![Message::user(content.into())])
    }

    /// 设置 system 指令。
    pub fn with_system(mut self, system: impl Into<String>) -> Self {
        self.system = Some(system.into());
        self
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
    /// assistant 内容块。
    pub content: MessageContent,
    /// provider 单独返回的可读推理内容。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_content: Option<String>,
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
    /// 使用内容创建响应。
    pub fn new(content: MessageContent) -> Self {
        Self {
            content,
            ..Self::default()
        }
    }

    /// 收集所有文本块。
    pub fn texts(&self) -> Vec<&str> {
        self.content.texts()
    }

    /// 收集所有工具调用。
    pub fn tool_calls(&self) -> Vec<&ToolCall> {
        self.content.tool_calls()
    }

    /// 是否包含推理内容块。
    pub fn contains_reasoning_content(&self) -> bool {
        self.content.contains_reasoning_content()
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
