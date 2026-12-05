//! 会话 IR 的不变量错误。

use super::message::Role;
use super::persisted::CONVERSATION_IR_VERSION;

/// 会话 IR 的内部不变量错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConversationError {
    /// 消息没有内容块。
    EmptyParts { role: Role },
    /// 工具消息没有结果。
    EmptyToolResults,
    /// 工具调用 ID 为空。
    EmptyToolCallId,
    /// 工具名称为空。
    EmptyToolName,
    /// provider opaque 内容只提供了 provider/model 之一。
    IncompleteProviderModel,
    /// 同一批次内出现重复的工具调用 ID。
    DuplicateToolCallId(String),
    /// 同一批次内出现重复的工具结果 ID。
    DuplicateToolResultId(String),
    /// 同一次请求中声明了重复的工具名称。
    DuplicateToolName(String),
    /// 工具结果数量与调用数量不一致。
    ToolResultCountMismatch { expected: usize, actual: usize },
    /// 某个工具调用缺少结果。
    MissingToolResult { call_id: String },
    /// 工具结果引用了批次中不存在的调用。
    UnexpectedToolResult { call_id: String },
    /// 工具结果的名称与调用不一致。
    ToolResultNameMismatch {
        call_id: String,
        expected: String,
        actual: String,
    },
    /// 不支持的会话 IR 版本。
    UnsupportedVersion { found: u32 },
}

impl std::fmt::Display for ConversationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyParts { role } => {
                write!(f, "{} message has no content parts", role.as_str())
            }
            Self::EmptyToolResults => f.write_str("tool message has no results"),
            Self::EmptyToolCallId => f.write_str("tool call id must not be empty"),
            Self::EmptyToolName => f.write_str("tool call name must not be empty"),
            Self::IncompleteProviderModel => {
                f.write_str("provider opaque content must include both provider and model")
            }
            Self::DuplicateToolCallId(call_id) => {
                write!(f, "duplicate tool call id `{call_id}`")
            }
            Self::DuplicateToolResultId(call_id) => {
                write!(f, "duplicate tool result id `{call_id}`")
            }
            Self::DuplicateToolName(name) => {
                write!(f, "duplicate tool name `{name}`")
            }
            Self::ToolResultCountMismatch { expected, actual } => {
                write!(
                    f,
                    "tool result count mismatch: expected {expected}, got {actual}"
                )
            }
            Self::MissingToolResult { call_id } => {
                write!(f, "tool call `{call_id}` has no result")
            }
            Self::UnexpectedToolResult { call_id } => {
                write!(f, "tool result references unknown call `{call_id}`")
            }
            Self::ToolResultNameMismatch {
                call_id,
                expected,
                actual,
            } => {
                write!(
                    f,
                    "tool result `{call_id}` name mismatch: expected `{expected}`, got `{actual}`"
                )
            }
            Self::UnsupportedVersion { found } => {
                write!(
                    f,
                    "unsupported conversation IR version {found}, expected {CONVERSATION_IR_VERSION}"
                )
            }
        }
    }
}

impl std::error::Error for ConversationError {}
