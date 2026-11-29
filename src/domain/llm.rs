//! 厂商中立的上下文 IR 与语言模型端口。
//!
//! 设计主线参考 `docs/LLM上下文协议与Rust中间表示设计.md`：
//!
//! - 持久化上下文是有序的 [`ContextItem`] 序列，而不是单纯的 message 列表；
//! - 工具调用、工具结果和推理内容都是独立 Item，配对与顺序由上下文保证；
//! - 提供商同源回放所需的不透明状态存放在 [`ItemMeta::replay_state`] 和
//!   [`ModelResponse::replay_state`]，业务层只保存、不解释；
//! - 无法识别的 content block 使用 [`ContentBlock::NonStandard`]，无法识别的
//!   Item 使用 [`ContextItem::ProviderOpaque`]，不允许静默丢弃；
//! - [`ModelResponse::raw`] 只保存厂商原始响应，供诊断和审计，不参与领域逻辑。
//!
//! 系统提示词位于 [`ModelRequest::system`]，不进入 Item 序列。工具调用和工具
//! 结果在 domain 中始终是独立 Item：OpenAI Chat 适配器把相邻的 ToolCall 折叠
//! 进 assistant message 的 `tool_calls[]`，并把每个 ToolResult 拆成独立的
//! `role = "tool"` 消息；Anthropic/Gemini 适配器则把它们合并回内容块。

use std::fmt;

use async_trait::async_trait;
use serde_json::Value;

use super::id::{ItemId, ToolCallId};

/// Item 的生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemStatus {
    /// 仍在生成或聚合中。
    InProgress,
    /// 已完成。
    Completed,
    /// 生成或处理失败。
    Failed,
}

/// 提供商同源回放状态。
///
/// 只有对应 provider/protocol 的 adapter 可以读取 `data`；领域层和应用层
/// 只能保存和传递，不得解释其中内容，也不得跨厂商传递。
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderState {
    /// 例如 `OpenAi`、`Anthropic`、`Gemini`。
    pub provider: String,
    /// 例如 `chat_completions`、`responses`、`messages`。
    pub protocol: String,
    /// 产生该状态时使用的模型。
    pub model: Option<String>,
    /// 原始 Item ID、签名、加密推理内容等不透明字段。
    pub data: Value,
}

/// 每个 Item 都携带的元数据。
#[derive(Debug, Clone, PartialEq)]
pub struct ItemMeta {
    /// Item 标识；provider 返回时必须原样保留。
    pub id: ItemId,
    /// Item 生命周期状态。
    pub status: ItemStatus,
    /// 同源回放状态。
    pub replay_state: Vec<ProviderState>,
}

impl ItemMeta {
    /// 创建指定状态的 Item 元数据，并生成新的本地 Item ID。
    pub fn new(status: ItemStatus) -> Self {
        Self {
            id: ItemId::generate(),
            status,
            replay_state: Vec::new(),
        }
    }

    /// 创建已完成的 Item 元数据。
    pub fn completed() -> Self {
        Self::new(ItemStatus::Completed)
    }

    /// 替换 Item ID。
    pub fn with_id(mut self, id: impl Into<ItemId>) -> Self {
        self.id = id.into();
        self
    }

    /// 附加一份同源回放状态。
    pub fn with_replay_state(mut self, state: ProviderState) -> Self {
        self.replay_state.push(state);
        self
    }
}

/// 媒体来源。
#[derive(Debug, Clone, PartialEq)]
pub enum MediaSource {
    /// 可公开访问或由厂商拉取的 URL。
    Url {
        /// 媒体 URL。
        url: String,
    },
    /// 内联的 base64 数据。
    Base64 {
        /// base64 编码后的数据。
        data: String,
    },
    /// 由外部存储持有的引用。
    ExternalRef {
        /// 外部引用标识。
        id: String,
    },
}

/// 媒体内容。
#[derive(Debug, Clone, PartialEq)]
pub struct Media {
    /// 媒体来源。
    pub source: MediaSource,
    /// MIME 类型。
    pub mime_type: Option<String>,
    /// 文件名。
    pub filename: Option<String>,
}

impl Media {
    /// 创建 URL 媒体。
    pub fn url(url: impl Into<String>) -> Self {
        Self {
            source: MediaSource::Url { url: url.into() },
            mime_type: None,
            filename: None,
        }
    }

    /// 创建内联 base64 媒体。
    pub fn base64(data: impl Into<String>, mime_type: impl Into<String>) -> Self {
        Self {
            source: MediaSource::Base64 { data: data.into() },
            mime_type: Some(mime_type.into()),
            filename: None,
        }
    }
}

/// 文本注解或引用。
#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    /// 注解类型。
    pub kind: String,
    /// 注解内容。
    pub payload: Value,
}

/// 消息或工具结果中的内容块。
///
/// 工具调用和工具结果不是 content block，而是独立的 [`ContextItem`]。
#[derive(Debug, Clone, PartialEq)]
pub enum ContentBlock {
    /// 文本。
    Text {
        /// 文本内容。
        text: String,
        /// 厂商返回的注解或引用。
        annotations: Vec<Annotation>,
    },
    /// 图片。
    Image(Media),
    /// 音频。
    Audio(Media),
    /// 视频。
    Video(Media),
    /// 文件。
    File(Media),
    /// 结构化 JSON。
    Json {
        /// JSON 值。
        value: Value,
    },
    /// 模型拒绝回答。
    Refusal {
        /// 拒绝原因。
        reason: Option<String>,
    },
    /// 业务层可忽略、但持久化时不能丢弃的厂商扩展内容。
    NonStandard {
        /// 扩展命名空间，应带 provider 前缀。
        namespace: String,
        /// 原始扩展内容。
        payload: Value,
    },
}

impl ContentBlock {
    /// 创建纯文本块。
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text {
            text: text.into(),
            annotations: Vec::new(),
        }
    }

    /// 创建 JSON 块。
    pub fn json(value: Value) -> Self {
        Self::Json { value }
    }
}

/// 用户消息 Item。
#[derive(Debug, Clone, PartialEq)]
pub struct UserMessage {
    /// Item 元数据。
    pub meta: ItemMeta,
    /// 内容片段。
    pub parts: Vec<ContentBlock>,
}

impl UserMessage {
    /// 创建纯文本用户消息。
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            meta: ItemMeta::completed(),
            parts: vec![ContentBlock::text(text)],
        }
    }

    /// 用内容片段创建用户消息。
    pub fn new(parts: Vec<ContentBlock>) -> Self {
        Self {
            meta: ItemMeta::completed(),
            parts,
        }
    }
}

/// 模型消息 Item。
#[derive(Debug, Clone, PartialEq)]
pub struct AssistantMessage {
    /// Item 元数据。
    pub meta: ItemMeta,
    /// 内容片段。
    pub parts: Vec<ContentBlock>,
}

impl AssistantMessage {
    /// 创建纯文本模型消息。
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            meta: ItemMeta::completed(),
            parts: vec![ContentBlock::text(text)],
        }
    }

    /// 用内容片段创建模型消息。
    pub fn new(parts: Vec<ContentBlock>) -> Self {
        Self {
            meta: ItemMeta::completed(),
            parts,
        }
    }
}

/// 模型发起的一次工具调用 Item。
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// Item 元数据。
    pub meta: ItemMeta,
    /// provider 生成的调用标识，必须原样回传。
    pub call_id: ToolCallId,
    /// 工具名称。
    pub name: String,
    /// 校验后的参数；只有合法 JSON 才能进入工具执行。
    pub arguments: Value,
    /// 原始 JSON 字符串，用于同源回放和排查。
    pub raw_arguments: Option<String>,
}

impl ToolCall {
    /// 创建一次工具调用。
    pub fn new(call_id: impl Into<ToolCallId>, name: impl Into<String>, arguments: Value) -> Self {
        Self {
            meta: ItemMeta::completed(),
            call_id: call_id.into(),
            name: name.into(),
            arguments,
            raw_arguments: None,
        }
    }

    /// 保留原始参数字符串。
    pub fn with_raw_arguments(mut self, raw_arguments: impl Into<String>) -> Self {
        self.raw_arguments = Some(raw_arguments.into());
        self
    }
}

/// 一次工具调用的执行结果 Item。
#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    /// Item 元数据。
    pub meta: ItemMeta,
    /// 对应的工具调用标识。
    pub call_id: ToolCallId,
    /// 工具输出内容。
    pub output: Vec<ContentBlock>,
    /// 是否为工具执行错误。
    pub is_error: bool,
}

impl ToolResult {
    /// 创建成功的文本工具结果。
    pub fn text(call_id: impl Into<ToolCallId>, content: impl Into<String>) -> Self {
        Self {
            meta: ItemMeta::completed(),
            call_id: call_id.into(),
            output: vec![ContentBlock::text(content)],
            is_error: false,
        }
    }

    /// 创建失败的文本工具结果。
    pub fn error(call_id: impl Into<ToolCallId>, content: impl Into<String>) -> Self {
        Self {
            meta: ItemMeta::completed(),
            call_id: call_id.into(),
            output: vec![ContentBlock::text(content)],
            is_error: true,
        }
    }
}

/// 模型推理 Item。
#[derive(Debug, Clone, PartialEq)]
pub struct Reasoning {
    /// Item 元数据。
    pub meta: ItemMeta,
    /// 推理摘要。
    pub summary: Vec<String>,
    /// 可读推理内容；不是所有提供商都会返回。
    pub content: Option<String>,
    /// 加密推理内容，仅供同源回放。
    pub encrypted_content: Option<String>,
}

impl Reasoning {
    /// 创建一份空推理 Item。
    pub fn new() -> Self {
        Self {
            meta: ItemMeta::completed(),
            summary: Vec::new(),
            content: None,
            encrypted_content: None,
        }
    }
}

impl Default for Reasoning {
    fn default() -> Self {
        Self::new()
    }
}

/// 无法识别的提供商 Item。
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderOpaque {
    /// Item 元数据。
    pub meta: ItemMeta,
    /// 原始 Item 内容。
    pub payload: Value,
}

/// 上下文中的一个有序 Item。
#[derive(Debug, Clone, PartialEq)]
pub enum ContextItem {
    /// 用户消息。
    UserMessage(UserMessage),
    /// 模型消息。
    AssistantMessage(AssistantMessage),
    /// 工具调用。
    ToolCall(ToolCall),
    /// 工具结果。
    ToolResult(ToolResult),
    /// 推理内容。
    Reasoning(Reasoning),
    /// 无法识别的厂商 Item。
    ProviderOpaque(ProviderOpaque),
}

impl ContextItem {
    /// 返回 Item 元数据。
    pub fn meta(&self) -> &ItemMeta {
        match self {
            Self::UserMessage(item) => &item.meta,
            Self::AssistantMessage(item) => &item.meta,
            Self::ToolCall(item) => &item.meta,
            Self::ToolResult(item) => &item.meta,
            Self::Reasoning(item) => &item.meta,
            Self::ProviderOpaque(item) => &item.meta,
        }
    }

    /// 返回可变的 Item 元数据。
    pub fn meta_mut(&mut self) -> &mut ItemMeta {
        match self {
            Self::UserMessage(item) => &mut item.meta,
            Self::AssistantMessage(item) => &mut item.meta,
            Self::ToolCall(item) => &mut item.meta,
            Self::ToolResult(item) => &mut item.meta,
            Self::Reasoning(item) => &mut item.meta,
            Self::ProviderOpaque(item) => &mut item.meta,
        }
    }

    /// 如果是工具调用，返回其引用。
    pub fn as_tool_call(&self) -> Option<&ToolCall> {
        match self {
            Self::ToolCall(item) => Some(item),
            _ => None,
        }
    }

    /// 如果是工具结果，返回其引用。
    pub fn as_tool_result(&self) -> Option<&ToolResult> {
        match self {
            Self::ToolResult(item) => Some(item),
            _ => None,
        }
    }
}

/// 工具定义。
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDefinition {
    /// 工具名称。
    pub name: String,
    /// 工具描述。
    pub description: Option<String>,
    /// 参数的 JSON Schema。
    pub parameters: Value,
}

/// 工具选择策略。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ToolChoice {
    /// 由模型自行决定是否调用工具。
    #[default]
    Auto,
    /// 禁止调用工具。
    None,
    /// 必须调用至少一个工具。
    Required,
    /// 必须调用指定工具。
    Named {
        /// 必须调用的工具名称。
        name: String,
    },
}

/// 一次补全请求。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelRequest {
    /// 系统提示词；对齐 Anthropic/Gemini 的顶层参数。
    pub system: Option<String>,
    /// 有序上下文 Item。
    pub input: Vec<ContextItem>,
    /// 可用工具。
    pub tools: Vec<ToolDefinition>,
    /// 工具选择策略。
    pub tool_choice: ToolChoice,
}

impl ModelRequest {
    /// 用上下文 Item 创建请求。
    pub fn new(input: Vec<ContextItem>) -> Self {
        Self {
            input,
            ..Self::default()
        }
    }
}

/// Token 用量。
///
/// 所有字段都是可选的：不同厂商的统计口径不同，不能假设每一项都存在。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Usage {
    /// 输入 token 数。
    pub input_tokens: Option<u64>,
    /// 输出 token 数。
    pub output_tokens: Option<u64>,
    /// 总 token 数。
    pub total_tokens: Option<u64>,
    /// 命中缓存的输入 token 数。
    pub cached_input_tokens: Option<u64>,
    /// 推理 token 数。
    pub reasoning_tokens: Option<u64>,
    /// 厂商特有的用量详情。
    pub details: Option<Value>,
}

/// 归一化后的结束原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinishReason {
    /// 模型自然结束。
    Stop,
    /// 达到长度上限。
    Length,
    /// 上下文超过模型上限。
    ContextExceeded,
    /// 模型请求调用工具。
    ToolCalls,
    /// 内容被安全策略拦截。
    ContentFilter,
    /// 模型拒绝回答。
    Refusal,
    /// 生成过程出错。
    Error,
    /// 其他厂商特有原因；原始值保存在 `raw_finish_reason`。
    Other,
}

/// 一次响应候选。
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    /// 候选包含的有序 Item。
    pub items: Vec<ContextItem>,
    /// 归一化后的结束原因。
    pub finish_reason: FinishReason,
    /// 厂商原始结束原因。
    pub raw_finish_reason: Option<String>,
}

/// 一次补全响应。
#[derive(Debug, Clone, PartialEq)]
pub struct ModelResponse {
    /// 厂商响应标识。
    pub provider_response_id: Option<String>,
    /// 响应候选。
    pub candidates: Vec<Candidate>,
    /// token 用量。
    pub usage: Usage,
    /// 响应级同源回放状态。
    pub replay_state: Vec<ProviderState>,
    /// 厂商原始响应，仅供诊断和审计。
    pub raw: Option<Value>,
}

/// LLM 端口错误。
///
/// 基础设施层负责把厂商错误映射到这些分类，上层据此决定重试、降级或终止，
/// 不需要理解厂商特有的错误码。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmError {
    /// 鉴权失败或 API key 无效。
    Authentication(String),
    /// 被厂商限流，可稍后重试。
    RateLimited(String),
    /// 请求超时。
    Timeout(String),
    /// 请求参数不合法，重试通常无效。
    InvalidRequest(String),
    /// 当前厂商或模型不支持所请求的能力。
    Unsupported(String),
    /// 网络或传输层失败。
    Transport(String),
    /// 其他厂商错误，保留原始描述。
    Provider(String),
}

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Authentication(message) => write!(f, "llm authentication failed: {message}"),
            Self::RateLimited(message) => write!(f, "llm rate limited: {message}"),
            Self::Timeout(message) => write!(f, "llm request timed out: {message}"),
            Self::InvalidRequest(message) => write!(f, "invalid llm request: {message}"),
            Self::Unsupported(message) => write!(f, "unsupported llm capability: {message}"),
            Self::Transport(message) => write!(f, "llm transport error: {message}"),
            Self::Provider(message) => write!(f, "llm provider error: {message}"),
        }
    }
}

impl std::error::Error for LlmError {}

/// 厂商中立的语言模型端口。
///
/// 上层只依赖该 trait；具体实现由 infrastructure 层的双向编解码器提供，
/// 并在 composition root 完成装配。流式能力使用独立的事件类型和状态机，
/// 不在 [`ModelResponse`] 中表达。
#[async_trait]
pub trait LanguageModel: Send + Sync + 'static {
    /// 执行一次非流式补全。
    async fn complete(&self, request: &ModelRequest) -> Result<ModelResponse, LlmError>;
}
