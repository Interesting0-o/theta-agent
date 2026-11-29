//! 把 Canonical Context 编译为面向编码的逻辑上下文。
//!
//! 逻辑上下文只存在于一次编码调用中，不构成第三套持久化 IR。

use crate::domain::llm::{
    AssistantMessage, ContextItem, LlmError, ModelRequest, ProviderOpaque, Reasoning, ToolCall,
    ToolChoice, ToolDefinition, ToolResult, UserMessage,
};

use super::conversion::ConversionReport;
use super::validator::ContextValidator;

/// 面向编码的逻辑上下文。
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledContext {
    /// 系统提示词。
    pub system: Option<String>,
    /// 工具声明。
    pub tools: Vec<ToolDefinition>,
    /// 工具选择策略。
    pub tool_choice: ToolChoice,
    /// 逻辑轮次、工具事务和回放区段。
    pub items: Vec<LogicalItem>,
    /// 编译阶段产生的转换报告。
    pub report: ConversionReport,
}

/// 逻辑上下文中的一个单元。
#[derive(Debug, Clone, PartialEq)]
pub enum LogicalItem {
    /// 用户消息。
    UserMessage(UserMessage),
    /// 同一轮 assistant 的文本、推理和工具调用，保持原始顺序。
    AssistantOutput(AssistantOutput),
    /// 与工具调用批次对应的结果。
    ToolResultBatch(Vec<ToolResult>),
    /// 同源且必须整体保留的回放区段。
    OpaqueReplay(Vec<ProviderOpaque>),
}

/// 同一轮 assistant 输出。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AssistantOutput {
    /// 按原始顺序排列的输出项。
    pub items: Vec<AssistantOutputItem>,
}

/// assistant 输出中的一项。
#[derive(Debug, Clone, PartialEq)]
pub enum AssistantOutputItem {
    /// assistant 消息。
    Message(AssistantMessage),
    /// 工具调用。
    ToolCall(ToolCall),
    /// 推理内容。
    Reasoning(Reasoning),
}

/// 共享的上下文编译器。
#[derive(Debug, Clone, Copy, Default)]
pub struct ContextCompiler {
    validator: ContextValidator,
}

impl ContextCompiler {
    /// 创建编译器。
    pub fn new() -> Self {
        Self::default()
    }

    /// 校验并编译请求上下文。
    pub fn compile(&self, request: &ModelRequest) -> Result<CompiledContext, LlmError> {
        self.validator.validate(&request.input)?;
        Ok(CompiledContext {
            system: request.system.clone(),
            tools: request.tools.clone(),
            tool_choice: request.tool_choice.clone(),
            items: compile_items(&request.input),
            report: ConversionReport::new(),
        })
    }
}

fn compile_items(items: &[ContextItem]) -> Vec<LogicalItem> {
    let mut logical = Vec::new();
    let mut index = 0;

    while index < items.len() {
        match &items[index] {
            ContextItem::UserMessage(message) => {
                logical.push(LogicalItem::UserMessage(message.clone()));
                index += 1;
            }
            ContextItem::AssistantMessage(_)
            | ContextItem::ToolCall(_)
            | ContextItem::Reasoning(_) => {
                let mut output = AssistantOutput::default();
                while index < items.len() {
                    match &items[index] {
                        ContextItem::AssistantMessage(message) => {
                            output
                                .items
                                .push(AssistantOutputItem::Message(message.clone()));
                            index += 1;
                        }
                        ContextItem::ToolCall(call) => {
                            output
                                .items
                                .push(AssistantOutputItem::ToolCall(call.clone()));
                            index += 1;
                        }
                        ContextItem::Reasoning(reasoning) => {
                            output
                                .items
                                .push(AssistantOutputItem::Reasoning(reasoning.clone()));
                            index += 1;
                        }
                        _ => break,
                    }
                }
                logical.push(LogicalItem::AssistantOutput(output));
            }
            ContextItem::ToolResult(_) => {
                let mut results = Vec::new();
                while index < items.len() {
                    if let ContextItem::ToolResult(result) = &items[index] {
                        results.push(result.clone());
                        index += 1;
                    } else {
                        break;
                    }
                }
                logical.push(LogicalItem::ToolResultBatch(results));
            }
            ContextItem::ProviderOpaque(_) => {
                let mut opaques = Vec::new();
                while index < items.len() {
                    if let ContextItem::ProviderOpaque(opaque) = &items[index] {
                        opaques.push(opaque.clone());
                        index += 1;
                    } else {
                        break;
                    }
                }
                logical.push(LogicalItem::OpaqueReplay(opaques));
            }
        }
    }

    logical
}
