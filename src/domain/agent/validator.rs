//! 目标无关的上下文结构校验。

use std::collections::HashSet;
use std::fmt;

use genai::chat::{ChatMessage, ChatRole, ContentPart};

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

/// 校验 genai 消息序列的基础不变量。
///
/// 只检查结构问题，不修改业务语义：
/// - 每个 ToolResponse 必须引用一个已出现的 ToolCall；
/// - ToolCall ID 不能重复；
/// - 新的用户输入出现时不能遗留未完成的工具调用；
/// - 上下文结束时不能遗留未完成的工具调用。
#[derive(Debug, Clone, Copy, Default)]
pub struct ContextValidator;

impl ContextValidator {
    /// 校验消息序列中的工具配对关系。
    pub fn validate(&self, messages: &[ChatMessage]) -> Result<(), ContextValidationError> {
        let mut pending = HashSet::new();
        let mut completed = HashSet::new();

        for message in messages {
            for part in message.content.parts() {
                match part {
                    ContentPart::ToolCall(call) => {
                        if pending.contains(&call.call_id) || completed.contains(&call.call_id) {
                            return Err(ContextValidationError::new(format!(
                                "duplicate tool call id `{}`",
                                call.call_id
                            )));
                        }
                        pending.insert(call.call_id.clone());
                    }
                    ContentPart::ToolResponse(response) => {
                        if !pending.remove(&response.call_id) {
                            return Err(ContextValidationError::new(format!(
                                "tool response references unknown or completed call id `{}`",
                                response.call_id
                            )));
                        }
                        completed.insert(response.call_id.clone());
                    }
                    _ => {}
                }
            }

            if message.role == ChatRole::User
                && let Some(call_id) = pending.iter().next()
            {
                return Err(ContextValidationError::new(format!(
                    "new user input while tool call `{call_id}` is still pending"
                )));
            }
        }

        if let Some(call_id) = pending.iter().next() {
            return Err(ContextValidationError::new(format!(
                "incomplete tool transaction: call `{call_id}` has no response"
            )));
        }

        Ok(())
    }
}
