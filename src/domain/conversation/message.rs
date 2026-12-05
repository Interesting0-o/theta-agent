//! 角色分型的会话消息。

use serde::{Deserialize, Serialize};

use super::error::ConversationError;
use super::options::MessageOptions;
use super::part::{AssistantPart, Binary, ProviderPart, UserPart};
use super::tool::{ToolCall, ToolResult};
use super::transaction::{ToolCallBatch, ToolResultBatch};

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
        Self::Assistant(AssistantMessage::from_tool_call(value))
    }
}

impl From<ToolResult> for Message {
    fn from(value: ToolResult) -> Self {
        Self::Tool(ToolMessage::from_result(value))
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

    /// 使用已构造的 user 消息创建消息。
    pub fn user_message(message: UserMessage) -> Self {
        Self::User(message)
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
    pub fn try_tool_batch(results: Vec<ToolResult>) -> Result<Self, ConversationError> {
        Ok(Self::Tool(ToolMessage::try_new(results)?))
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

    /// 返回消息级选项。
    pub fn options(&self) -> Option<&MessageOptions> {
        match self {
            Self::System(message) => message.options(),
            Self::User(message) => message.options(),
            Self::Assistant(message) => message.options(),
            Self::Tool(message) => message.options(),
        }
    }

    /// 收集当前消息中所有可读文本。
    pub fn texts(&self) -> Vec<&str> {
        match self {
            Self::System(message) => vec![message.text()],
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
            Self::Tool(message) => message.results().iter().collect(),
            _ => Vec::new(),
        }
    }
}

/// 系统指令消息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemMessage {
    /// 系统文本。
    text: String,
    /// 可选的 provider-neutral 消息选项。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    options: Option<MessageOptions>,
}

impl SystemMessage {
    /// 创建系统消息。
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            options: None,
        }
    }

    /// 附加消息选项。
    pub fn with_options(mut self, options: impl Into<MessageOptions>) -> Self {
        self.options = Some(options.into());
        self
    }

    /// 系统文本。
    pub fn text(&self) -> &str {
        &self.text
    }

    /// 消息级选项。
    pub fn options(&self) -> Option<&MessageOptions> {
        self.options.as_ref()
    }
}

/// 用户消息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "UserMessageRepr")]
pub struct UserMessage {
    /// 有序用户内容块。
    parts: Vec<UserPart>,
    /// 可选的 provider-neutral 消息选项。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    options: Option<MessageOptions>,
}

impl UserMessage {
    /// 创建只包含一条文本的用户消息。
    pub fn from_text(text: impl Into<String>) -> Self {
        Self::from_parts_unchecked(vec![UserPart::Text(text.into())], None)
    }

    /// 创建只包含二进制内容的用户消息。
    pub fn from_binary(binary: Binary) -> Self {
        Self::from_parts_unchecked(vec![UserPart::Binary(binary)], None)
    }

    /// 创建只包含 provider opaque 内容的用户消息。
    pub fn from_provider_part(part: ProviderPart) -> Self {
        Self::from_parts_unchecked(vec![UserPart::Provider(part)], None)
    }

    /// 追加文本内容。
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.parts.push(UserPart::Text(text.into()));
        self
    }

    /// 追加二进制内容。
    pub fn with_binary(mut self, binary: Binary) -> Self {
        self.parts.push(UserPart::Binary(binary));
        self
    }

    /// 追加 provider opaque 内容。
    pub fn with_provider_part(mut self, part: ProviderPart) -> Self {
        self.parts.push(UserPart::Provider(part));
        self
    }

    /// 附加消息选项。
    pub fn with_options(mut self, options: impl Into<MessageOptions>) -> Self {
        self.options = Some(options.into());
        self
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

    /// 收集所有二进制内容块。
    pub fn binaries(&self) -> Vec<&Binary> {
        self.parts
            .iter()
            .filter_map(|part| match part {
                UserPart::Binary(binary) => Some(binary),
                _ => None,
            })
            .collect()
    }

    /// 消息级选项。
    pub fn options(&self) -> Option<&MessageOptions> {
        self.options.as_ref()
    }

    pub(crate) fn parts(&self) -> &[UserPart] {
        &self.parts
    }

    pub(crate) fn try_from_parts(
        parts: Vec<UserPart>,
        options: Option<MessageOptions>,
    ) -> Result<Self, ConversationError> {
        if parts.is_empty() {
            return Err(ConversationError::EmptyParts { role: Role::User });
        }
        Ok(Self { parts, options })
    }

    fn from_parts_unchecked(parts: Vec<UserPart>, options: Option<MessageOptions>) -> Self {
        Self { parts, options }
    }
}

#[derive(Deserialize)]
struct UserMessageRepr {
    parts: Vec<UserPart>,
    #[serde(default)]
    options: Option<MessageOptions>,
}

impl TryFrom<UserMessageRepr> for UserMessage {
    type Error = ConversationError;

    fn try_from(value: UserMessageRepr) -> Result<Self, Self::Error> {
        Self::try_from_parts(value.parts, value.options)
    }
}

/// 模型输出消息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "AssistantMessageRepr")]
pub struct AssistantMessage {
    /// 有序 assistant 内容块。
    parts: Vec<AssistantPart>,
    /// 可选的 provider-neutral 消息选项。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    options: Option<MessageOptions>,
}

impl AssistantMessage {
    /// 创建只包含一条文本的 assistant 消息。
    pub fn from_text(text: impl Into<String>) -> Self {
        Self::from_parts_unchecked(vec![AssistantPart::Text(text.into())], None)
    }

    /// 创建只包含推理内容的 assistant 消息。
    pub fn from_reasoning(reasoning: impl Into<String>) -> Self {
        Self::from_parts_unchecked(vec![AssistantPart::Reasoning(reasoning.into())], None)
    }

    /// 创建只包含 thought signature 的 assistant 消息。
    pub fn from_thought_signature(signature: impl Into<String>) -> Self {
        Self::from_parts_unchecked(
            vec![AssistantPart::ThoughtSignature(signature.into())],
            None,
        )
    }

    /// 创建只包含一个工具调用的 assistant 消息。
    pub fn from_tool_call(call: ToolCall) -> Self {
        Self::from_parts_unchecked(vec![AssistantPart::ToolCall(call)], None)
    }

    /// 使用多个工具调用创建 assistant 消息。
    pub fn try_from_tool_calls(calls: Vec<ToolCall>) -> Result<Self, ConversationError> {
        let calls = ToolCallBatch::try_new(calls)?;
        if calls.is_empty() {
            return Err(ConversationError::EmptyParts {
                role: Role::Assistant,
            });
        }
        Ok(Self::from_parts_unchecked(
            calls
                .into_calls()
                .into_iter()
                .map(AssistantPart::ToolCall)
                .collect::<Vec<_>>(),
            None,
        ))
    }

    /// 创建只包含 provider opaque 内容的 assistant 消息。
    pub fn from_provider_part(part: ProviderPart) -> Self {
        Self::from_parts_unchecked(vec![AssistantPart::Provider(part)], None)
    }

    /// 追加文本内容。
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.parts.push(AssistantPart::Text(text.into()));
        self
    }

    /// 追加推理内容。
    pub fn with_reasoning(mut self, reasoning: impl Into<String>) -> Self {
        self.parts.push(AssistantPart::Reasoning(reasoning.into()));
        self
    }

    /// 追加 thought signature。
    pub fn with_thought_signature(mut self, signature: impl Into<String>) -> Self {
        self.parts
            .push(AssistantPart::ThoughtSignature(signature.into()));
        self
    }

    /// 追加工具调用；重复 call id 会失败。
    pub fn try_with_tool_call(mut self, call: ToolCall) -> Result<Self, ConversationError> {
        if self
            .tool_calls()
            .iter()
            .any(|existing| existing.call_id() == call.call_id())
        {
            return Err(ConversationError::DuplicateToolCallId(
                call.call_id().to_string(),
            ));
        }
        self.parts.push(AssistantPart::ToolCall(call));
        Ok(self)
    }

    /// 追加 provider opaque 内容。
    pub fn with_provider_part(mut self, part: ProviderPart) -> Self {
        self.parts.push(AssistantPart::Provider(part));
        self
    }

    /// 附加消息选项。
    pub fn with_options(mut self, options: impl Into<MessageOptions>) -> Self {
        self.options = Some(options.into());
        self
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

    /// 收集所有 thought signatures，包括工具调用上的签名。
    pub fn thought_signatures(&self) -> Vec<&str> {
        let mut signatures = Vec::new();
        for part in &self.parts {
            match part {
                AssistantPart::ThoughtSignature(signature) => {
                    signatures.push(signature.as_str());
                }
                AssistantPart::ToolCall(call) => {
                    if let Some(values) = call.thought_signatures() {
                        signatures.extend(values.iter().map(String::as_str));
                    }
                }
                _ => {}
            }
        }
        signatures
    }

    /// 消息级选项。
    pub fn options(&self) -> Option<&MessageOptions> {
        self.options.as_ref()
    }

    pub(crate) fn parts(&self) -> &[AssistantPart] {
        &self.parts
    }

    pub(crate) fn try_from_parts(
        parts: Vec<AssistantPart>,
        options: Option<MessageOptions>,
    ) -> Result<Self, ConversationError> {
        if parts.is_empty() {
            return Err(ConversationError::EmptyParts {
                role: Role::Assistant,
            });
        }
        let calls = parts
            .iter()
            .filter_map(|part| match part {
                AssistantPart::ToolCall(call) => Some(call.clone()),
                _ => None,
            })
            .collect();
        ToolCallBatch::try_new(calls)?;
        Ok(Self { parts, options })
    }

    fn from_parts_unchecked(parts: Vec<AssistantPart>, options: Option<MessageOptions>) -> Self {
        Self { parts, options }
    }
}

#[derive(Deserialize)]
struct AssistantMessageRepr {
    parts: Vec<AssistantPart>,
    #[serde(default)]
    options: Option<MessageOptions>,
}

impl TryFrom<AssistantMessageRepr> for AssistantMessage {
    type Error = ConversationError;

    fn try_from(value: AssistantMessageRepr) -> Result<Self, Self::Error> {
        Self::try_from_parts(value.parts, value.options)
    }
}

/// 工具结果消息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ToolMessageRepr")]
pub struct ToolMessage {
    /// 有序工具结果。
    results: Vec<ToolResult>,
    /// 可选的 provider-neutral 消息选项。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    options: Option<MessageOptions>,
}

impl ToolMessage {
    /// 使用工具结果创建消息。
    pub fn try_new(results: Vec<ToolResult>) -> Result<Self, ConversationError> {
        Self::try_from_results(results, None)
    }

    /// 创建只包含一个工具结果的消息。
    pub fn from_result(result: ToolResult) -> Self {
        Self::from_results_unchecked(vec![result], None)
    }

    /// 附加消息选项。
    pub fn with_options(mut self, options: impl Into<MessageOptions>) -> Self {
        self.options = Some(options.into());
        self
    }

    /// 所有工具结果。
    pub fn results(&self) -> &[ToolResult] {
        &self.results
    }

    /// 消息级选项。
    pub fn options(&self) -> Option<&MessageOptions> {
        self.options.as_ref()
    }

    pub(crate) fn try_from_results(
        results: Vec<ToolResult>,
        options: Option<MessageOptions>,
    ) -> Result<Self, ConversationError> {
        let results = ToolResultBatch::try_new(results)?;
        if results.is_empty() {
            return Err(ConversationError::EmptyToolResults);
        }
        Ok(Self {
            results: results.into_results(),
            options,
        })
    }

    fn from_results_unchecked(results: Vec<ToolResult>, options: Option<MessageOptions>) -> Self {
        Self { results, options }
    }
}

#[derive(Deserialize)]
struct ToolMessageRepr {
    results: Vec<ToolResult>,
    #[serde(default)]
    options: Option<MessageOptions>,
}

impl TryFrom<ToolMessageRepr> for ToolMessage {
    type Error = ConversationError;

    fn try_from(value: ToolMessageRepr) -> Result<Self, Self::Error> {
        Self::try_from_results(value.results, value.options)
    }
}
