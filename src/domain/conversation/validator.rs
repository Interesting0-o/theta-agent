//! 目标无关的上下文结构校验。
//!
//! 校验被拆成两个谓词：
//! - [`StateInvariant`] 约束运行中的会话状态，允许以未完成的工具调用结尾；
//! - [`SendableContext`] 约束出站上下文，要求所有工具调用都已完成。
//!
//! 二者共享同一条工具配对规则，只是对尾部 pending 调用的要求不同。

use std::collections::HashSet;
use std::fmt;

use super::message::Message;

/// 上下文结构校验错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextValidationError {
    message: String,
}

impl ContextValidationError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ContextValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ContextValidationError {}

/// 运行中会话状态的结构不变量。
///
/// 允许消息序列以 pending 的工具调用结尾，因为“已发出工具调用、等待结果”
/// 是运行时的合法中间态。仍然拒绝：
/// - ToolResult 引用未知或已完成的 ToolCall；
/// - ToolCall ID 重复；
/// - pending 期间插入新的 User/System 消息。
#[derive(Debug, Clone, Copy, Default)]
pub struct StateInvariant;

impl StateInvariant {
    /// 校验运行中的消息序列。
    pub fn validate(&self, messages: &[Message]) -> Result<(), ContextValidationError> {
        validate_tool_transactions(messages, false)
    }
}

/// 可发送给模型的上下文不变量。
///
/// 在 [`StateInvariant`] 的基础上，还要求上下文结束时没有 pending 的工具
/// 调用。出站前应使用该谓词。
#[derive(Debug, Clone, Copy, Default)]
pub struct SendableContext;

impl SendableContext {
    /// 校验收敛后的出站消息序列。
    pub fn validate(&self, messages: &[Message]) -> Result<(), ContextValidationError> {
        validate_tool_transactions(messages, true)
    }
}

/// 兼容旧命名的出站校验入口；等价于 [`SendableContext`]。
#[derive(Debug, Clone, Copy, Default)]
pub struct ContextValidator;

impl ContextValidator {
    /// 校验消息序列中的工具配对关系。
    pub fn validate(&self, messages: &[Message]) -> Result<(), ContextValidationError> {
        SendableContext.validate(messages)
    }
}

fn validate_tool_transactions(
    messages: &[Message],
    require_complete: bool,
) -> Result<(), ContextValidationError> {
    let mut pending = HashSet::new();
    let mut completed = HashSet::new();

    for message in messages {
        match message {
            Message::Assistant(assistant) => {
                for call in assistant.tool_calls() {
                    if pending.contains(call.call_id()) || completed.contains(call.call_id()) {
                        return Err(ContextValidationError::new(format!(
                            "duplicate tool call id `{}`",
                            call.call_id()
                        )));
                    }
                    pending.insert(call.call_id().to_string());
                }
            }
            Message::Tool(tool) => {
                for result in tool.results() {
                    if !pending.remove(result.call_id()) {
                        return Err(ContextValidationError::new(format!(
                            "tool result references unknown or completed call id `{}`",
                            result.call_id()
                        )));
                    }
                    completed.insert(result.call_id().to_string());
                }
            }
            Message::User(_) | Message::System(_) => {
                if let Some(call_id) = pending.iter().next() {
                    return Err(ContextValidationError::new(format!(
                        "new user or system input while tool call `{call_id}` is still pending"
                    )));
                }
            }
        }
    }

    if require_complete && let Some(call_id) = pending.iter().next() {
        return Err(ContextValidationError::new(format!(
            "incomplete tool transaction: call `{call_id}` has no response"
        )));
    }

    Ok(())
}
