use async_openai::types::chat::{
    ChatCompletionMessageToolCalls, ChatCompletionResponseMessage,
    ChatCompletionResponseMessageAnnotation, CompletionUsage, CreateChatCompletionResponse,
    FinishReason as WireFinishReason,
};
use serde_json::Value;

use crate::domain::llm::{
    Annotation, AssistantMessage, Candidate, ContentBlock, ContextItem, FinishReason, ItemMeta,
    LlmError, ModelResponse, ProviderOpaque, ProviderState, ToolCall, Usage,
};

use super::profile::OpenAiChatProfile;

pub(super) fn decode_response(
    profile: &OpenAiChatProfile,
    response: CreateChatCompletionResponse,
) -> Result<ModelResponse, LlmError> {
    let raw = serde_json::to_value(&response).ok();
    let model = response.model.clone();
    let usage = decode_usage(response.usage.as_ref());
    let replay_state = vec![ProviderState {
        provider: profile.provider.clone(),
        protocol: profile.protocol.clone(),
        model: Some(model),
        data: serde_json::json!({ "response_id": response.id }),
    }];

    let mut candidates = Vec::with_capacity(response.choices.len());
    for choice in response.choices {
        let items = decode_message(choice.message)?;
        let (finish_reason, raw_finish_reason) = decode_finish_reason(choice.finish_reason);
        candidates.push(Candidate {
            items,
            finish_reason,
            raw_finish_reason,
        });
    }

    Ok(ModelResponse {
        provider_response_id: Some(response.id),
        candidates,
        usage,
        replay_state,
        raw,
    })
}

fn decode_message(message: ChatCompletionResponseMessage) -> Result<Vec<ContextItem>, LlmError> {
    let mut items = Vec::new();
    let mut parts = Vec::new();
    let annotations = message.annotations.unwrap_or_default();
    let mut annotations_used = false;

    if let Some(content) = message.content.filter(|content| !content.is_empty()) {
        let annotations = annotations
            .iter()
            .map(|annotation| {
                let (kind, payload) = match annotation.clone() {
                    ChatCompletionResponseMessageAnnotation::UrlCitation { url_citation } => (
                        "url_citation".to_string(),
                        serde_json::to_value(url_citation).unwrap_or(Value::Null),
                    ),
                };
                Annotation { kind, payload }
            })
            .collect();
        annotations_used = true;
        parts.push(ContentBlock::Text {
            text: content,
            annotations,
        });
    }

    if let Some(refusal) = message.refusal.filter(|refusal| !refusal.is_empty()) {
        parts.push(ContentBlock::Refusal {
            reason: Some(refusal),
        });
    }

    if !annotations_used && !annotations.is_empty() {
        items.push(ContextItem::ProviderOpaque(ProviderOpaque {
            meta: ItemMeta::completed(),
            payload: serde_json::to_value(&annotations).unwrap_or(Value::Null),
        }));
    }

    if !parts.is_empty() {
        items.push(ContextItem::AssistantMessage(AssistantMessage::new(parts)));
    }

    if let Some(tool_calls) = message.tool_calls {
        for tool_call in tool_calls {
            match tool_call {
                ChatCompletionMessageToolCalls::Function(call) => {
                    let raw_arguments = call.function.arguments;
                    let arguments = serde_json::from_str(&raw_arguments).map_err(|error| {
                        LlmError::Provider(format!(
                            "tool call `{}` returned invalid JSON arguments: {error}",
                            call.id
                        ))
                    })?;
                    items.push(ContextItem::ToolCall(
                        ToolCall::new(call.id, call.function.name, arguments)
                            .with_raw_arguments(raw_arguments),
                    ));
                }
                ChatCompletionMessageToolCalls::Custom(call) => {
                    items.push(ContextItem::ProviderOpaque(ProviderOpaque {
                        meta: ItemMeta::completed(),
                        payload: serde_json::to_value(call).unwrap_or(Value::Null),
                    }));
                }
            }
        }
    }

    Ok(items)
}

fn decode_usage(usage: Option<&CompletionUsage>) -> Usage {
    let Some(usage) = usage else {
        return Usage::default();
    };
    Usage {
        input_tokens: Some(u64::from(usage.prompt_tokens)),
        output_tokens: Some(u64::from(usage.completion_tokens)),
        total_tokens: Some(u64::from(usage.total_tokens)),
        cached_input_tokens: usage
            .prompt_tokens_details
            .as_ref()
            .and_then(|details| details.cached_tokens)
            .map(u64::from),
        reasoning_tokens: usage
            .completion_tokens_details
            .as_ref()
            .and_then(|details| details.reasoning_tokens)
            .map(u64::from),
        details: None,
    }
}

fn decode_finish_reason(reason: Option<WireFinishReason>) -> (FinishReason, Option<String>) {
    match reason {
        Some(WireFinishReason::Stop) => (FinishReason::Stop, Some("stop".to_string())),
        Some(WireFinishReason::Length) => (FinishReason::Length, Some("length".to_string())),
        Some(WireFinishReason::ToolCalls) => {
            (FinishReason::ToolCalls, Some("tool_calls".to_string()))
        }
        Some(WireFinishReason::ContentFilter) => (
            FinishReason::ContentFilter,
            Some("content_filter".to_string()),
        ),
        Some(WireFinishReason::FunctionCall) => {
            (FinishReason::ToolCalls, Some("function_call".to_string()))
        }
        None => (FinishReason::Other, None),
    }
}
