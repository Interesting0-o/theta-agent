//! domain 会话 IR 与 genai 类型之间的双向映射。
//!
//! 这是全项目唯一允许引用 `genai::chat` 的模块。领域层、事件层和应用层只使用
//! [`crate::domain::conversation`] 中的类型。
//!
//! 映射损失说明：
//! - genai `ToolResponse` 没有成功/失败字段，domain `ToolResult.status` 只保留在
//!   theta 内部；编码回 genai 时只发送 `content`，从 genai 解码时状态为
//!   [`ToolResultStatus::Success`]。
//! - provider opaque 内容需要 provider 和 model 同时存在才能还原 `ModelIden`；
//!   缺失时返回显式错误，而不是静默丢弃。
//! - 角色分型禁止把工具调用写进 user 消息，也禁止把普通文本写进 tool 消息；
//!   从 genai 解码到非法组合时返回显式错误。

use genai::adapter::AdapterKind;
use genai::chat as g;
use genai::{ModelIden, ModelName};

use crate::domain::conversation::{
    self as domain, AssistantMessage, AssistantPart, Binary, BinarySource, CacheControl,
    ChatRequest, ChatResponse, CompletionTokensDetails, Message, MessageOptions, ModelId,
    PromptTokensDetails, ProviderPart, StopReason, SystemMessage, ToolCall, ToolMessage, ToolName,
    ToolResult, ToolResultStatus, ToolSpec, Usage, UserMessage, UserPart,
};

/// domain ↔ genai 映射错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConversionError {
    /// provider 标识无法映射到 genai adapter。
    UnknownProvider(String),
    /// provider opaque 内容有 model 但缺少 provider。
    MissingProvider(String),
    /// provider opaque 内容有 provider 但缺少 model。
    MissingModel(String),
    /// 需要回放/编码的响应没有模型标识。
    MissingModelId,
    /// genai 内容类型与该消息角色不兼容。
    InvalidRoleContent {
        /// 消息角色。
        role: &'static str,
        /// genai 内容类型。
        content: &'static str,
    },
}

impl std::fmt::Display for ConversionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownProvider(provider) => {
                write!(f, "unknown provider `{provider}`")
            }
            Self::MissingProvider(model) => {
                write!(
                    f,
                    "provider opaque content has model `{model}` but no provider"
                )
            }
            Self::MissingModel(provider) => {
                write!(
                    f,
                    "provider opaque content has provider `{provider}` but no model"
                )
            }
            Self::MissingModelId => write!(f, "chat response has no model identifier"),
            Self::InvalidRoleContent { role, content } => {
                write!(f, "invalid content `{content}` for {role} message")
            }
        }
    }
}

impl std::error::Error for ConversionError {}

fn invalid_content(role: &'static str, content: &'static str) -> ConversionError {
    ConversionError::InvalidRoleContent { role, content }
}

/// 把 domain 请求编码为 genai 请求。
///
/// system 指令作为普通 `role=system` 消息发送，不再写入 genai 的顶层
/// `system` 字段。
pub fn request_to_genai(request: &ChatRequest) -> Result<g::ChatRequest, ConversionError> {
    let messages = request
        .messages
        .iter()
        .map(message_to_genai)
        .collect::<Result<Vec<_>, _>>()?;
    let tools = if request.tools.is_empty() {
        None
    } else {
        Some(
            request
                .tools
                .iter()
                .map(tool_spec_to_genai)
                .collect::<Result<Vec<_>, _>>()?,
        )
    };

    Ok(g::ChatRequest {
        system: None,
        messages,
        tools,
        previous_response_id: request.previous_response_id.clone(),
        store: request.store,
    })
}

/// 把 genai 请求解码为 domain 请求。
pub fn request_from_genai(request: g::ChatRequest) -> Result<ChatRequest, ConversionError> {
    let mut messages = Vec::new();
    if let Some(system) = request.system {
        messages.push(Message::system(system));
    }
    for message in request.messages {
        messages.push(message_from_genai(message)?);
    }

    Ok(ChatRequest {
        messages,
        tools: request
            .tools
            .unwrap_or_default()
            .into_iter()
            .map(tool_spec_from_genai)
            .collect(),
        previous_response_id: request.previous_response_id,
        store: request.store,
    })
}

/// 把 domain 消息编码为 genai 消息。
pub fn message_to_genai(message: &Message) -> Result<g::ChatMessage, ConversionError> {
    let (role, content, options) = match message {
        Message::System(message) => (
            g::ChatRole::System,
            g::MessageContent::from_parts(vec![g::ContentPart::Text(message.text.clone())]),
            message.options.as_ref(),
        ),
        Message::User(message) => (
            g::ChatRole::User,
            g::MessageContent::from_parts(
                message
                    .parts
                    .iter()
                    .map(user_part_to_genai)
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            message.options.as_ref(),
        ),
        Message::Assistant(message) => (
            g::ChatRole::Assistant,
            g::MessageContent::from_parts(
                message
                    .parts
                    .iter()
                    .map(assistant_part_to_genai)
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            message.options.as_ref(),
        ),
        Message::Tool(message) => (
            g::ChatRole::Tool,
            g::MessageContent::from_parts(
                message
                    .results
                    .iter()
                    .map(|result| g::ContentPart::ToolResponse(tool_result_to_genai(result)))
                    .collect::<Vec<_>>(),
            ),
            message.options.as_ref(),
        ),
    };

    Ok(g::ChatMessage {
        role,
        content,
        options: options.map(message_options_to_genai),
    })
}

/// 把 genai 消息解码为 domain 消息。
pub fn message_from_genai(message: g::ChatMessage) -> Result<Message, ConversionError> {
    let options = message.options.map(message_options_from_genai);

    match message.role {
        g::ChatRole::System => {
            let mut texts = Vec::new();
            for part in message.content.into_parts() {
                match part {
                    g::ContentPart::Text(text) => texts.push(text),
                    other => return Err(invalid_content("system", content_part_name(&other))),
                }
            }
            Ok(Message::System(SystemMessage {
                text: texts.join("\n"),
                options,
            }))
        }
        g::ChatRole::User => {
            let mut parts = Vec::new();
            for part in message.content.into_parts() {
                parts.push(match part {
                    g::ContentPart::Text(text) => UserPart::Text(text),
                    g::ContentPart::Binary(binary) => UserPart::Binary(binary_from_genai(binary)),
                    g::ContentPart::Custom(part) => {
                        UserPart::Provider(provider_part_from_genai(part))
                    }
                    other => return Err(invalid_content("user", content_part_name(&other))),
                });
            }
            Ok(Message::User(UserMessage { parts, options }))
        }
        g::ChatRole::Assistant => {
            let mut parts = Vec::new();
            for part in message.content.into_parts() {
                parts.push(assistant_part_from_genai(part)?);
            }
            Ok(Message::Assistant(AssistantMessage { parts, options }))
        }
        g::ChatRole::Tool => {
            let mut results = Vec::new();
            for part in message.content.into_parts() {
                match part {
                    g::ContentPart::ToolResponse(result) => {
                        results.push(tool_result_from_genai(result));
                    }
                    other => return Err(invalid_content("tool", content_part_name(&other))),
                }
            }
            Ok(Message::Tool(ToolMessage { results, options }))
        }
    }
}

/// 把 domain 响应解码为可持久化类型。
pub fn response_from_genai(response: g::ChatResponse) -> Result<ChatResponse, ConversionError> {
    let mut parts = Vec::new();
    for part in response.content.into_parts() {
        parts.push(assistant_part_from_genai(part)?);
    }

    if let Some(reasoning) = response.reasoning_content
        && !parts
            .iter()
            .any(|part| matches!(part, AssistantPart::Reasoning(_)))
    {
        parts.push(AssistantPart::Reasoning(reasoning));
    }

    Ok(ChatResponse {
        message: AssistantMessage::new(parts),
        model: Some(model_id_from_genai(response.model_iden)),
        provider_model: Some(model_id_from_genai(response.provider_model_iden)),
        stop_reason: response.stop_reason.map(stop_reason_from_genai),
        usage: usage_from_genai(response.usage),
        raw_body: response.captured_raw_body,
        response_id: response.response_id,
    })
}

/// 把 domain 响应编码为 genai 响应。
pub fn response_to_genai(response: ChatResponse) -> Result<g::ChatResponse, ConversionError> {
    let ChatResponse {
        message,
        model,
        provider_model,
        stop_reason,
        usage,
        raw_body,
        response_id,
    } = response;

    let model_iden = model
        .as_ref()
        .ok_or(ConversionError::MissingModelId)
        .and_then(model_id_to_genai)?;
    let provider_model_iden = provider_model
        .as_ref()
        .map(model_id_to_genai)
        .transpose()?
        .unwrap_or_else(|| model_iden.clone());
    let content = g::MessageContent::from_parts(
        message
            .parts
            .iter()
            .map(assistant_part_to_genai)
            .collect::<Result<Vec<_>, _>>()?,
    );

    Ok(g::ChatResponse {
        content,
        reasoning_content: None,
        model_iden,
        provider_model_iden,
        stop_reason: stop_reason.map(stop_reason_to_genai),
        usage: usage_to_genai(usage),
        captured_raw_body: raw_body,
        response_id,
    })
}

fn content_part_name(part: &g::ContentPart) -> &'static str {
    match part {
        g::ContentPart::Text(_) => "text",
        g::ContentPart::Binary(_) => "binary",
        g::ContentPart::ToolCall(_) => "tool_call",
        g::ContentPart::ToolResponse(_) => "tool_response",
        g::ContentPart::ReasoningContent(_) => "reasoning",
        g::ContentPart::ThoughtSignature(_) => "thought_signature",
        g::ContentPart::Custom(_) => "provider",
    }
}

fn user_part_to_genai(part: &UserPart) -> Result<g::ContentPart, ConversionError> {
    match part {
        UserPart::Text(text) => Ok(g::ContentPart::Text(text.clone())),
        UserPart::Binary(binary) => Ok(g::ContentPart::Binary(binary_to_genai(binary))),
        UserPart::Provider(part) => Ok(g::ContentPart::Custom(provider_part_to_genai(part)?)),
    }
}

fn assistant_part_to_genai(part: &AssistantPart) -> Result<g::ContentPart, ConversionError> {
    match part {
        AssistantPart::Text(text) => Ok(g::ContentPart::Text(text.clone())),
        AssistantPart::Reasoning(reasoning) => {
            Ok(g::ContentPart::ReasoningContent(reasoning.clone()))
        }
        AssistantPart::ThoughtSignature(signature) => {
            Ok(g::ContentPart::ThoughtSignature(signature.clone()))
        }
        AssistantPart::ToolCall(call) => Ok(g::ContentPart::ToolCall(tool_call_to_genai(call))),
        AssistantPart::Provider(part) => Ok(g::ContentPart::Custom(provider_part_to_genai(part)?)),
    }
}

fn assistant_part_from_genai(part: g::ContentPart) -> Result<AssistantPart, ConversionError> {
    match part {
        g::ContentPart::Text(text) => Ok(AssistantPart::Text(text)),
        g::ContentPart::ReasoningContent(reasoning) => Ok(AssistantPart::Reasoning(reasoning)),
        g::ContentPart::ThoughtSignature(signature) => {
            Ok(AssistantPart::ThoughtSignature(signature))
        }
        g::ContentPart::ToolCall(call) => Ok(AssistantPart::ToolCall(tool_call_from_genai(call))),
        g::ContentPart::Custom(part) => Ok(AssistantPart::Provider(provider_part_from_genai(part))),
        other => Err(invalid_content("assistant", content_part_name(&other))),
    }
}

fn binary_to_genai(binary: &Binary) -> g::Binary {
    g::Binary {
        content_type: binary.content_type.clone(),
        source: match &binary.source {
            BinarySource::Url(url) => g::BinarySource::Url(url.clone()),
            BinarySource::Base64(data) => g::BinarySource::Base64(data.clone().into()),
        },
        name: binary.name.clone(),
    }
}

fn binary_from_genai(binary: g::Binary) -> Binary {
    Binary {
        content_type: binary.content_type,
        source: match binary.source {
            g::BinarySource::Url(url) => BinarySource::Url(url),
            g::BinarySource::Base64(data) => BinarySource::Base64(data.to_string()),
        },
        name: binary.name,
    }
}

fn tool_call_to_genai(call: &ToolCall) -> g::ToolCall {
    g::ToolCall {
        call_id: call.call_id.clone(),
        fn_name: call.name.clone(),
        fn_arguments: call.arguments.clone(),
        thought_signatures: call.thought_signatures.clone(),
    }
}

fn tool_call_from_genai(call: g::ToolCall) -> ToolCall {
    ToolCall {
        call_id: call.call_id,
        name: call.fn_name,
        arguments: call.fn_arguments,
        thought_signatures: call.thought_signatures,
    }
}

fn tool_result_to_genai(result: &ToolResult) -> g::ToolResponse {
    g::ToolResponse {
        call_id: result.call_id.clone(),
        fn_name: result.name.clone(),
        content: result.content.clone(),
    }
}

fn tool_result_from_genai(result: g::ToolResponse) -> ToolResult {
    ToolResult {
        call_id: result.call_id,
        name: result.fn_name,
        content: result.content,
        status: ToolResultStatus::Success,
    }
}

fn provider_part_to_genai(part: &ProviderPart) -> Result<g::CustomPart, ConversionError> {
    let model_iden = match (&part.provider, &part.model) {
        (None, None) => None,
        (Some(provider), Some(model)) => {
            let adapter = AdapterKind::from_lower_str(provider)
                .ok_or_else(|| ConversionError::UnknownProvider(provider.clone()))?;
            Some(ModelIden::new(adapter, model.clone()))
        }
        (None, Some(model)) => return Err(ConversionError::MissingProvider(model.clone())),
        (Some(provider), None) => return Err(ConversionError::MissingModel(provider.clone())),
    };
    Ok(g::CustomPart {
        model_iden,
        data: part.data.clone(),
    })
}

fn provider_part_from_genai(part: g::CustomPart) -> ProviderPart {
    ProviderPart {
        provider: part
            .model_iden
            .as_ref()
            .map(|model| model.adapter_kind.as_lower_str().to_string()),
        model: part
            .model_iden
            .as_ref()
            .map(|model| model.model_name.to_string()),
        data: part.data,
    }
}

fn tool_spec_to_genai(spec: &ToolSpec) -> Result<g::Tool, ConversionError> {
    let name = match &spec.name {
        ToolName::WebSearch => g::ToolName::WebSearch,
        ToolName::Custom(name) => g::ToolName::Custom(name.clone()),
    };
    let config = spec.provider_config.as_ref().map(|value| {
        if matches!(&spec.name, ToolName::WebSearch) {
            match serde_json::from_value::<g::WebSearchConfig>(value.clone()) {
                Ok(config) => g::ToolConfig::WebSearch(config),
                Err(_) => g::ToolConfig::Custom(value.clone()),
            }
        } else {
            g::ToolConfig::Custom(value.clone())
        }
    });

    Ok(g::Tool {
        name,
        description: spec.description.clone(),
        schema: spec.schema.clone(),
        custom_format: spec.custom_format.clone(),
        strict: spec.strict,
        config,
        cache_control: spec.cache_control.map(cache_control_to_genai),
        eager_input_streaming: spec.eager_input_streaming,
    })
}

fn tool_spec_from_genai(spec: g::Tool) -> ToolSpec {
    ToolSpec {
        name: match spec.name {
            g::ToolName::WebSearch => ToolName::WebSearch,
            g::ToolName::Custom(name) => ToolName::Custom(name),
        },
        description: spec.description,
        schema: spec.schema,
        custom_format: spec.custom_format,
        strict: spec.strict,
        provider_config: spec.config.and_then(|config| match config {
            g::ToolConfig::WebSearch(config) => serde_json::to_value(config).ok(),
            g::ToolConfig::Custom(value) => Some(value),
        }),
        cache_control: spec.cache_control.map(cache_control_from_genai),
        eager_input_streaming: spec.eager_input_streaming,
    }
}

fn message_options_to_genai(options: &MessageOptions) -> g::MessageOptions {
    g::MessageOptions {
        cache_control: options.cache_control.map(cache_control_to_genai),
    }
}

fn message_options_from_genai(options: g::MessageOptions) -> MessageOptions {
    MessageOptions {
        cache_control: options.cache_control.map(cache_control_from_genai),
    }
}

fn cache_control_to_genai(cache: CacheControl) -> g::CacheControl {
    match cache {
        CacheControl::Ephemeral => g::CacheControl::Ephemeral,
        CacheControl::Memory => g::CacheControl::Memory,
        CacheControl::Ephemeral5m => g::CacheControl::Ephemeral5m,
        CacheControl::Ephemeral1h => g::CacheControl::Ephemeral1h,
        CacheControl::Ephemeral24h => g::CacheControl::Ephemeral24h,
    }
}

fn cache_control_from_genai(cache: g::CacheControl) -> CacheControl {
    match cache {
        g::CacheControl::Ephemeral => CacheControl::Ephemeral,
        g::CacheControl::Memory => CacheControl::Memory,
        g::CacheControl::Ephemeral5m => CacheControl::Ephemeral5m,
        g::CacheControl::Ephemeral1h => CacheControl::Ephemeral1h,
        g::CacheControl::Ephemeral24h => CacheControl::Ephemeral24h,
    }
}

fn model_id_from_genai(model: ModelIden) -> ModelId {
    ModelId {
        provider: model.adapter_kind.as_lower_str().to_string(),
        model: model.model_name.to_string(),
    }
}

fn model_id_to_genai(model: &ModelId) -> Result<ModelIden, ConversionError> {
    let adapter = AdapterKind::from_lower_str(&model.provider)
        .ok_or_else(|| ConversionError::UnknownProvider(model.provider.clone()))?;
    Ok(ModelIden::new(
        adapter,
        ModelName::from(model.model.clone()),
    ))
}

fn stop_reason_from_genai(reason: g::StopReason) -> StopReason {
    match reason {
        g::StopReason::Completed(raw) => StopReason::Completed(raw),
        g::StopReason::MaxTokens(raw) => StopReason::MaxTokens(raw),
        g::StopReason::ToolCall(raw) => StopReason::ToolCall(raw),
        g::StopReason::ContentFilter(raw) => StopReason::ContentFilter(raw),
        g::StopReason::StopSequence(raw) => StopReason::StopSequence(raw),
        g::StopReason::Other(raw) => StopReason::Other(raw),
    }
}

fn stop_reason_to_genai(reason: StopReason) -> g::StopReason {
    match reason {
        StopReason::Completed(raw) => g::StopReason::Completed(raw),
        StopReason::MaxTokens(raw) => g::StopReason::MaxTokens(raw),
        StopReason::ToolCall(raw) => g::StopReason::ToolCall(raw),
        StopReason::ContentFilter(raw) => g::StopReason::ContentFilter(raw),
        StopReason::StopSequence(raw) => g::StopReason::StopSequence(raw),
        StopReason::Other(raw) => g::StopReason::Other(raw),
    }
}

fn usage_from_genai(usage: g::Usage) -> Usage {
    Usage {
        prompt_tokens: usage.prompt_tokens,
        prompt_tokens_details: usage
            .prompt_tokens_details
            .map(|details| PromptTokensDetails {
                cache_creation_tokens: details.cache_creation_tokens,
                cache_creation_details: details.cache_creation_details.map(|details| {
                    domain::CacheCreationDetails {
                        ephemeral_5m_tokens: details.ephemeral_5m_tokens,
                        ephemeral_1h_tokens: details.ephemeral_1h_tokens,
                    }
                }),
                cached_tokens: details.cached_tokens,
                audio_tokens: details.audio_tokens,
            }),
        completion_tokens: usage.completion_tokens,
        completion_tokens_details: usage.completion_tokens_details.map(|details| {
            CompletionTokensDetails {
                accepted_prediction_tokens: details.accepted_prediction_tokens,
                rejected_prediction_tokens: details.rejected_prediction_tokens,
                reasoning_tokens: details.reasoning_tokens,
                audio_tokens: details.audio_tokens,
            }
        }),
        total_tokens: usage.total_tokens,
    }
}

fn usage_to_genai(usage: Usage) -> g::Usage {
    g::Usage {
        prompt_tokens: usage.prompt_tokens,
        prompt_tokens_details: usage
            .prompt_tokens_details
            .map(|details| g::PromptTokensDetails {
                cache_creation_tokens: details.cache_creation_tokens,
                cache_creation_details: details.cache_creation_details.map(|details| {
                    g::CacheCreationDetails {
                        ephemeral_5m_tokens: details.ephemeral_5m_tokens,
                        ephemeral_1h_tokens: details.ephemeral_1h_tokens,
                    }
                }),
                cached_tokens: details.cached_tokens,
                audio_tokens: details.audio_tokens,
            }),
        completion_tokens: usage.completion_tokens,
        completion_tokens_details: usage.completion_tokens_details.map(|details| {
            g::CompletionTokensDetails {
                accepted_prediction_tokens: details.accepted_prediction_tokens,
                rejected_prediction_tokens: details.rejected_prediction_tokens,
                reasoning_tokens: details.reasoning_tokens,
                audio_tokens: details.audio_tokens,
            }
        }),
        total_tokens: usage.total_tokens,
    }
}
