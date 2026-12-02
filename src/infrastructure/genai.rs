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

use genai::adapter::AdapterKind;
use genai::chat as g;
use genai::{ModelIden, ModelName};

use crate::domain::conversation::{
    self as domain, Binary, BinarySource, CacheControl, ChatRequest, ChatResponse,
    CompletionTokensDetails, ContentPart, Message, MessageContent, MessageOptions, ModelId,
    PromptTokensDetails, ProviderPart, Role, StopReason, ToolCall, ToolName, ToolResult,
    ToolResultStatus, ToolSpec, Usage,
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
        }
    }
}

impl std::error::Error for ConversionError {}

/// 把 domain 请求编码为 genai 请求。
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
        system: request.system.clone(),
        messages,
        tools,
        previous_response_id: request.previous_response_id.clone(),
        store: request.store,
    })
}

/// 把 genai 请求解码为 domain 请求。
pub fn request_from_genai(request: g::ChatRequest) -> ChatRequest {
    ChatRequest {
        system: request.system,
        messages: request
            .messages
            .into_iter()
            .map(message_from_genai)
            .collect(),
        tools: request
            .tools
            .unwrap_or_default()
            .into_iter()
            .map(tool_spec_from_genai)
            .collect(),
        previous_response_id: request.previous_response_id,
        store: request.store,
    }
}

/// 把 domain 消息编码为 genai 消息。
pub fn message_to_genai(message: &Message) -> Result<g::ChatMessage, ConversionError> {
    Ok(g::ChatMessage {
        role: role_to_genai(message.role),
        content: content_to_genai(&message.content)?,
        options: message.options.as_ref().map(message_options_to_genai),
    })
}

/// 把 genai 消息解码为 domain 消息。
pub fn message_from_genai(message: g::ChatMessage) -> Message {
    Message {
        role: role_from_genai(message.role),
        content: content_from_genai(message.content),
        options: message.options.map(message_options_from_genai),
    }
}

/// 把 domain 内容编码为 genai 内容。
pub fn content_to_genai(content: &MessageContent) -> Result<g::MessageContent, ConversionError> {
    let parts = content
        .parts()
        .iter()
        .map(content_part_to_genai)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(g::MessageContent::from_parts(parts))
}

/// 把 genai 内容解码为 domain 内容。
pub fn content_from_genai(content: g::MessageContent) -> MessageContent {
    MessageContent::from_parts(
        content
            .into_parts()
            .into_iter()
            .map(content_part_from_genai)
            .collect::<Vec<_>>(),
    )
}

/// 把 domain 响应解码为可持久化类型。
pub fn response_from_genai(response: g::ChatResponse) -> ChatResponse {
    ChatResponse {
        content: content_from_genai(response.content),
        reasoning_content: response.reasoning_content,
        model: Some(model_id_from_genai(response.model_iden)),
        provider_model: Some(model_id_from_genai(response.provider_model_iden)),
        stop_reason: response.stop_reason.map(stop_reason_from_genai),
        usage: usage_from_genai(response.usage),
        raw_body: response.captured_raw_body,
        response_id: response.response_id,
    }
}

/// 把 domain 响应编码为 genai 响应。
pub fn response_to_genai(response: ChatResponse) -> Result<g::ChatResponse, ConversionError> {
    let model_iden = response
        .model
        .as_ref()
        .ok_or(ConversionError::MissingModelId)
        .and_then(model_id_to_genai)?;
    let provider_model_iden = response
        .provider_model
        .as_ref()
        .map(model_id_to_genai)
        .transpose()?
        .unwrap_or_else(|| model_iden.clone());

    Ok(g::ChatResponse {
        content: content_to_genai(&response.content)?,
        reasoning_content: response.reasoning_content,
        model_iden,
        provider_model_iden,
        stop_reason: response.stop_reason.map(stop_reason_to_genai),
        usage: usage_to_genai(response.usage),
        captured_raw_body: response.raw_body,
        response_id: response.response_id,
    })
}

fn content_part_to_genai(part: &ContentPart) -> Result<g::ContentPart, ConversionError> {
    match part {
        ContentPart::Text(text) => Ok(g::ContentPart::Text(text.clone())),
        ContentPart::Binary(binary) => Ok(g::ContentPart::Binary(binary_to_genai(binary))),
        ContentPart::ToolCall(call) => Ok(g::ContentPart::ToolCall(tool_call_to_genai(call))),
        ContentPart::ToolResult(result) => {
            Ok(g::ContentPart::ToolResponse(tool_result_to_genai(result)))
        }
        ContentPart::Reasoning(reasoning) => {
            Ok(g::ContentPart::ReasoningContent(reasoning.clone()))
        }
        ContentPart::ThoughtSignature(signature) => {
            Ok(g::ContentPart::ThoughtSignature(signature.clone()))
        }
        ContentPart::Provider(part) => Ok(g::ContentPart::Custom(provider_part_to_genai(part)?)),
    }
}

fn content_part_from_genai(part: g::ContentPart) -> ContentPart {
    match part {
        g::ContentPart::Text(text) => ContentPart::Text(text),
        g::ContentPart::Binary(binary) => ContentPart::Binary(binary_from_genai(binary)),
        g::ContentPart::ToolCall(call) => ContentPart::ToolCall(tool_call_from_genai(call)),
        g::ContentPart::ToolResponse(result) => {
            ContentPart::ToolResult(tool_result_from_genai(result))
        }
        g::ContentPart::ReasoningContent(reasoning) => ContentPart::Reasoning(reasoning),
        g::ContentPart::ThoughtSignature(signature) => ContentPart::ThoughtSignature(signature),
        g::ContentPart::Custom(part) => ContentPart::Provider(provider_part_from_genai(part)),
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

fn role_to_genai(role: Role) -> g::ChatRole {
    match role {
        Role::System => g::ChatRole::System,
        Role::User => g::ChatRole::User,
        Role::Assistant => g::ChatRole::Assistant,
        Role::Tool => g::ChatRole::Tool,
    }
}

fn role_from_genai(role: g::ChatRole) -> Role {
    match role {
        g::ChatRole::System => Role::System,
        g::ChatRole::User => Role::User,
        g::ChatRole::Assistant => Role::Assistant,
        g::ChatRole::Tool => Role::Tool,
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
