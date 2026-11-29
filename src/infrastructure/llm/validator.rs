//! 目标无关的上下文结构校验。

use std::collections::HashSet;

use crate::domain::llm::{ContextItem, LlmError};

/// 校验 Canonical Context 的基础不变量。
///
/// 只检查结构问题，不修改业务语义：
/// - 每个 ToolResult 必须引用一个已出现的 ToolCall；
/// - ToolCall ID 不能重复；
/// - 新的用户输入出现时不能遗留未完成的工具调用；
/// - 上下文结束时不能遗留未完成的工具调用。
#[derive(Debug, Clone, Copy, Default)]
pub struct ContextValidator;

impl ContextValidator {
    /// 校验上下文 Item 序列。
    pub fn validate(&self, items: &[ContextItem]) -> Result<(), LlmError> {
        let mut pending = HashSet::new();
        let mut completed = HashSet::new();

        for item in items {
            match item {
                ContextItem::UserMessage(_) => {
                    if let Some(call_id) = pending.iter().next() {
                        return Err(LlmError::InvalidRequest(format!(
                            "new user input while tool call `{call_id}` is still pending"
                        )));
                    }
                }
                ContextItem::ToolCall(call) => {
                    let call_id = call.call_id.to_string();
                    if pending.contains(&call_id) || completed.contains(&call_id) {
                        return Err(LlmError::InvalidRequest(format!(
                            "duplicate tool call id `{call_id}`"
                        )));
                    }
                    pending.insert(call_id);
                }
                ContextItem::ToolResult(result) => {
                    let call_id = result.call_id.to_string();
                    if !pending.remove(&call_id) {
                        return Err(LlmError::InvalidRequest(format!(
                            "tool result references unknown or completed call id `{call_id}`"
                        )));
                    }
                    completed.insert(call_id);
                }
                ContextItem::AssistantMessage(_)
                | ContextItem::Reasoning(_)
                | ContextItem::ProviderOpaque(_) => {}
            }
        }

        if let Some(call_id) = pending.iter().next() {
            return Err(LlmError::InvalidRequest(format!(
                "incomplete tool transaction: call `{call_id}` has no result"
            )));
        }

        Ok(())
    }
}
