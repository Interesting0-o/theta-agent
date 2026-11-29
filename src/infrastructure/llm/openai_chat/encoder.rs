use async_openai::types::chat::{
    ChatCompletionMessageToolCall, ChatCompletionMessageToolCalls, ChatCompletionNamedToolChoice,
    ChatCompletionRequestAssistantMessage, ChatCompletionRequestAssistantMessageContent,
    ChatCompletionRequestAssistantMessageContentPart, ChatCompletionRequestMessage,
    ChatCompletionRequestMessageContentPartImage, ChatCompletionRequestMessageContentPartText,
    ChatCompletionRequestSystemMessage, ChatCompletionRequestSystemMessageContent,
    ChatCompletionRequestToolMessage, ChatCompletionRequestToolMessageContent,
    ChatCompletionRequestUserMessage, ChatCompletionRequestUserMessageContent,
    ChatCompletionRequestUserMessageContentPart, ChatCompletionTool,
    ChatCompletionToolChoiceOption, ChatCompletionTools, CreateChatCompletionRequest, FunctionCall,
    FunctionName, FunctionObject, ImageUrl, ToolChoiceOptions,
};

use crate::domain::llm::{
    Annotation, LlmError, Media, MediaSource, ToolCall, ToolChoice, ToolDefinition, ToolResult,
    UserMessage,
};
use crate::infrastructure::llm::compiler::{
    AssistantOutput, AssistantOutputItem, CompiledContext, LogicalItem,
};
use crate::infrastructure::llm::conversion::{ConversionAction, ConversionReport};

use super::profile::{OpenAiChatProfile, ReasoningReplayPolicy};

/// 编码结果：厂商 wire request 加转换报告。
#[derive(Debug, Clone)]
pub struct EncodedRequest {
    /// OpenAI Chat wire request。
    pub wire: CreateChatCompletionRequest,
    /// 本次编码的有损转换报告。
    pub report: ConversionReport,
}

pub(super) fn encode_request(
    model: &str,
    profile: &OpenAiChatProfile,
    compiled: CompiledContext,
) -> Result<EncodedRequest, LlmError> {
    let CompiledContext {
        system,
        tools,
        tool_choice,
        items,
        mut report,
    } = compiled;

    let mut messages = Vec::new();
    if let Some(system) = system {
        messages.push(ChatCompletionRequestMessage::System(
            ChatCompletionRequestSystemMessage {
                content: ChatCompletionRequestSystemMessageContent::Text(system),
                name: None,
            },
        ));
    }

    for item in items {
        match item {
            LogicalItem::UserMessage(message) => {
                messages.push(ChatCompletionRequestMessage::User(encode_user_message(
                    &message,
                    &mut report,
                )?));
            }
            LogicalItem::AssistantOutput(output) => {
                if let Some(message) = encode_assistant_output(output, profile, &mut report)? {
                    messages.push(ChatCompletionRequestMessage::Assistant(message));
                }
            }
            LogicalItem::ToolResultBatch(results) => {
                for result in results {
                    messages.push(ChatCompletionRequestMessage::Tool(encode_tool_result(
                        &result,
                        &mut report,
                    )?));
                }
            }
            LogicalItem::OpaqueReplay(opaques) => {
                let item_id = opaques
                    .first()
                    .map(|opaque| opaque.meta.id.to_string())
                    .unwrap_or_default();
                return Err(LlmError::Unsupported(format!(
                    "openai chat completions cannot encode provider opaque item `{item_id}`"
                )));
            }
        }
    }

    let tools = encode_tools(&tools);
    let tool_choice = if tools.is_none() {
        None
    } else {
        encode_tool_choice(&tool_choice)
    };

    Ok(EncodedRequest {
        wire: CreateChatCompletionRequest {
            messages,
            model: model.to_string(),
            tools,
            tool_choice,
            stream: Some(false),
            ..Default::default()
        },
        report,
    })
}

fn encode_user_message(
    message: &UserMessage,
    report: &mut ConversionReport,
) -> Result<ChatCompletionRequestUserMessage, LlmError> {
    let content = if let [crate::domain::llm::ContentBlock::Text { text, annotations }] =
        message.parts.as_slice()
    {
        warn_text_annotations(annotations, &message.meta.id, report);
        ChatCompletionRequestUserMessageContent::Text(text.clone())
    } else {
        let mut wire_parts = Vec::with_capacity(message.parts.len());
        for part in &message.parts {
            match part {
                crate::domain::llm::ContentBlock::Text { text, annotations } => {
                    warn_text_annotations(annotations, &message.meta.id, report);
                    wire_parts.push(ChatCompletionRequestUserMessageContentPart::Text(
                        ChatCompletionRequestMessageContentPartText { text: text.clone() },
                    ));
                }
                crate::domain::llm::ContentBlock::Image(media) => {
                    wire_parts.push(ChatCompletionRequestUserMessageContentPart::ImageUrl(
                        ChatCompletionRequestMessageContentPartImage {
                            image_url: ImageUrl {
                                url: encode_media_url(media)?,
                                detail: None,
                            },
                        },
                    ));
                }
                crate::domain::llm::ContentBlock::Json { value } => {
                    wire_parts.push(ChatCompletionRequestUserMessageContentPart::Text(
                        ChatCompletionRequestMessageContentPartText {
                            text: serde_json::to_string(value).map_err(|error| {
                                LlmError::InvalidRequest(format!(
                                    "failed to encode json block: {error}"
                                ))
                            })?,
                        },
                    ));
                }
                crate::domain::llm::ContentBlock::Refusal { .. } => {
                    return Err(LlmError::Unsupported(
                        "refusal block cannot be encoded as user content".to_string(),
                    ));
                }
                crate::domain::llm::ContentBlock::Audio(_)
                | crate::domain::llm::ContentBlock::Video(_)
                | crate::domain::llm::ContentBlock::File(_) => {
                    return Err(LlmError::Unsupported(
                        "openai chat adapter does not support this media type".to_string(),
                    ));
                }
                crate::domain::llm::ContentBlock::NonStandard { namespace, .. } => {
                    return Err(LlmError::Unsupported(format!(
                        "openai chat adapter cannot encode non-standard block `{namespace}`"
                    )));
                }
            }
        }
        ChatCompletionRequestUserMessageContent::Array(wire_parts)
    };

    Ok(ChatCompletionRequestUserMessage {
        content,
        name: None,
    })
}

fn encode_assistant_output(
    output: AssistantOutput,
    profile: &OpenAiChatProfile,
    report: &mut ConversionReport,
) -> Result<Option<ChatCompletionRequestAssistantMessage>, LlmError> {
    let mut text_parts = Vec::new();
    let mut refusal = None;
    let mut tool_calls = Vec::new();

    for item in output.items {
        match item {
            AssistantOutputItem::Message(message) => {
                for part in &message.parts {
                    match part {
                        crate::domain::llm::ContentBlock::Text { text, annotations } => {
                            warn_text_annotations(annotations, &message.meta.id, report);
                            text_parts.push(text.clone());
                        }
                        crate::domain::llm::ContentBlock::Refusal { reason } => {
                            refusal = reason.clone();
                        }
                        crate::domain::llm::ContentBlock::NonStandard { namespace, .. } => {
                            return Err(LlmError::Unsupported(format!(
                                "openai chat adapter cannot encode non-standard block `{namespace}`"
                            )));
                        }
                        crate::domain::llm::ContentBlock::Image(_)
                        | crate::domain::llm::ContentBlock::Audio(_)
                        | crate::domain::llm::ContentBlock::Video(_)
                        | crate::domain::llm::ContentBlock::File(_)
                        | crate::domain::llm::ContentBlock::Json { .. } => {
                            return Err(LlmError::Unsupported(
                                "openai chat adapter does not support this assistant content block"
                                    .to_string(),
                            ));
                        }
                    }
                }
            }
            AssistantOutputItem::ToolCall(call) => tool_calls.push(encode_tool_call(&call)?),
            AssistantOutputItem::Reasoning(reasoning) => match profile.reasoning_replay {
                ReasoningReplayPolicy::Error => {
                    return Err(LlmError::Unsupported(format!(
                        "openai chat completions cannot replay reasoning item `{}` without a provider profile",
                        reasoning.meta.id
                    )));
                }
                ReasoningReplayPolicy::WarnAndDrop => {
                    report.warn(
                        "openai_chat.reasoning_dropped",
                        Some(reasoning.meta.id.clone()),
                        "reasoning item is not representable in openai chat and was dropped",
                        ConversionAction::WarnAndDrop,
                    );
                }
            },
        }
    }

    let content = match text_parts.as_slice() {
        [] => None,
        [text] => Some(ChatCompletionRequestAssistantMessageContent::Text(
            text.clone(),
        )),
        texts => Some(ChatCompletionRequestAssistantMessageContent::Array(
            texts
                .iter()
                .map(|text| {
                    ChatCompletionRequestAssistantMessageContentPart::Text(
                        ChatCompletionRequestMessageContentPartText { text: text.clone() },
                    )
                })
                .collect(),
        )),
    };

    if content.is_none() && refusal.is_none() && tool_calls.is_empty() {
        return Ok(None);
    }

    Ok(Some(ChatCompletionRequestAssistantMessage {
        content,
        refusal,
        tool_calls: if tool_calls.is_empty() {
            None
        } else {
            Some(tool_calls)
        },
        ..Default::default()
    }))
}

fn encode_tool_result(
    result: &ToolResult,
    report: &mut ConversionReport,
) -> Result<ChatCompletionRequestToolMessage, LlmError> {
    if result.is_error {
        report.warn(
            "openai_chat.tool_result_error_flag_dropped",
            Some(result.meta.id.clone()),
            "openai chat has no tool result error flag; is_error was dropped",
            ConversionAction::WarnAndDrop,
        );
    }

    Ok(ChatCompletionRequestToolMessage {
        content: ChatCompletionRequestToolMessageContent::Text(encode_tool_output(&result.output)?),
        tool_call_id: result.call_id.to_string(),
    })
}

fn warn_text_annotations(
    annotations: &[Annotation],
    item_id: &crate::domain::id::ItemId,
    report: &mut ConversionReport,
) {
    if !annotations.is_empty() {
        report.warn(
            "openai_chat.text_annotations_dropped",
            Some(item_id.clone()),
            "openai chat cannot re-encode text annotations; they were dropped",
            ConversionAction::WarnAndDrop,
        );
    }
}

fn encode_tool_call(call: &ToolCall) -> Result<ChatCompletionMessageToolCalls, LlmError> {
    let arguments = match &call.raw_arguments {
        Some(raw) => raw.clone(),
        None => serde_json::to_string(&call.arguments).map_err(|error| {
            LlmError::InvalidRequest(format!("failed to encode tool arguments: {error}"))
        })?,
    };
    Ok(ChatCompletionMessageToolCalls::Function(
        ChatCompletionMessageToolCall {
            id: call.call_id.to_string(),
            function: FunctionCall {
                name: call.name.clone(),
                arguments,
            },
        },
    ))
}

fn encode_tool_output(output: &[crate::domain::llm::ContentBlock]) -> Result<String, LlmError> {
    let mut text = Vec::new();
    for part in output {
        match part {
            crate::domain::llm::ContentBlock::Text { text: value, .. } => {
                text.push(value.clone());
            }
            crate::domain::llm::ContentBlock::Json { value } => {
                text.push(serde_json::to_string(value).map_err(|error| {
                    LlmError::InvalidRequest(format!("failed to encode tool json output: {error}"))
                })?);
            }
            crate::domain::llm::ContentBlock::Image(_)
            | crate::domain::llm::ContentBlock::Audio(_)
            | crate::domain::llm::ContentBlock::Video(_)
            | crate::domain::llm::ContentBlock::File(_) => {
                return Err(LlmError::Unsupported(
                    "openai chat tool messages only support text output".to_string(),
                ));
            }
            crate::domain::llm::ContentBlock::Refusal { reason } => {
                text.push(reason.clone().unwrap_or_default());
            }
            crate::domain::llm::ContentBlock::NonStandard { namespace, .. } => {
                return Err(LlmError::Unsupported(format!(
                    "openai chat adapter cannot encode non-standard tool output `{namespace}`"
                )));
            }
        }
    }
    Ok(text.join("\n"))
}

fn encode_media_url(media: &Media) -> Result<String, LlmError> {
    match &media.source {
        MediaSource::Url { url } => Ok(url.clone()),
        MediaSource::Base64 { data } => {
            let mime = media
                .mime_type
                .as_deref()
                .unwrap_or("application/octet-stream");
            Ok(format!("data:{mime};base64,{data}"))
        }
        MediaSource::ExternalRef { id } => Err(LlmError::Unsupported(format!(
            "openai chat adapter cannot resolve external media reference `{id}`"
        ))),
    }
}

fn encode_tools(tools: &[ToolDefinition]) -> Option<Vec<ChatCompletionTools>> {
    if tools.is_empty() {
        return None;
    }
    Some(
        tools
            .iter()
            .map(|tool| {
                ChatCompletionTools::Function(ChatCompletionTool {
                    function: FunctionObject {
                        name: tool.name.clone(),
                        description: tool.description.clone(),
                        parameters: Some(tool.parameters.clone()),
                        strict: None,
                    },
                })
            })
            .collect(),
    )
}

fn encode_tool_choice(tool_choice: &ToolChoice) -> Option<ChatCompletionToolChoiceOption> {
    Some(match tool_choice {
        ToolChoice::Auto => ChatCompletionToolChoiceOption::Mode(ToolChoiceOptions::Auto),
        ToolChoice::None => ChatCompletionToolChoiceOption::Mode(ToolChoiceOptions::None),
        ToolChoice::Required => ChatCompletionToolChoiceOption::Mode(ToolChoiceOptions::Required),
        ToolChoice::Named { name } => {
            ChatCompletionToolChoiceOption::Function(ChatCompletionNamedToolChoice {
                function: FunctionName { name: name.clone() },
            })
        }
    })
}
