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
//!
//! 生产路径只使用请求编码和响应解码；反向映射保留给回放和测试，因此非测试
//! 构建允许这部分映射暂时未被调用。

#![cfg_attr(not(test), allow(dead_code))]

use genai::adapter::AdapterKind;
use genai::chat as g;
use genai::{ModelIden, ModelName};

use crate::domain::conversation::{
    self as domain, AssistantMessage, AssistantPart, Binary, BinarySource, CacheControl,
    ChatRequest, ChatResponse, CompletionTokensDetails, ConversationError, Message, MessageOptions,
    ModelId, PromptTokensDetails, ProviderPart, StopReason, SystemMessage, TokenCount, ToolCall,
    ToolMessage, ToolName, ToolResult, ToolResultStatus, ToolSpec, Usage, UserMessage, UserPart,
};

/// domain ↔ genai 映射错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConversionError {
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
    /// domain 消息不满足内部不变量。
    Conversation(ConversationError),
}

impl From<ConversationError> for ConversionError {
    fn from(value: ConversationError) -> Self {
        Self::Conversation(value)
    }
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
            Self::Conversation(error) => write!(f, "invalid conversation message: {error}"),
        }
    }
}

impl std::error::Error for ConversionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Conversation(error) => Some(error),
            _ => None,
        }
    }
}

fn invalid_content(role: &'static str, content: &'static str) -> ConversionError {
    ConversionError::InvalidRoleContent { role, content }
}

/// 把 domain 请求编码为 genai 请求。
///
/// system 指令作为普通 `role=system` 消息发送，不再写入 genai 的顶层
/// `system` 字段。
pub(crate) fn request_to_genai(request: &ChatRequest) -> Result<g::ChatRequest, ConversionError> {
    let messages = request
        .messages()
        .iter()
        .map(message_to_genai)
        .collect::<Result<Vec<_>, _>>()?;
    let tools = if request.tools().is_empty() {
        None
    } else {
        Some(
            request
                .tools()
                .iter()
                .map(tool_spec_to_genai)
                .collect::<Result<Vec<_>, _>>()?,
        )
    };

    Ok(g::ChatRequest {
        system: None,
        messages,
        tools,
        previous_response_id: request
            .provider()
            .previous_response_id()
            .map(str::to_string),
        store: request.provider().store(),
    })
}

/// 把 genai 请求解码为 domain 请求。
pub(crate) fn request_from_genai(request: g::ChatRequest) -> Result<ChatRequest, ConversionError> {
    let mut messages = Vec::new();
    if let Some(system) = request.system {
        messages.push(Message::system(system));
    }
    for message in request.messages {
        messages.push(message_from_genai(message)?);
    }

    let tools = request
        .tools
        .unwrap_or_default()
        .into_iter()
        .map(tool_spec_from_genai)
        .collect::<Result<Vec<_>, _>>()?;
    let mut chat_request = ChatRequest::new(messages).with_tools(tools)?;
    if let Some(response_id) = request.previous_response_id {
        chat_request = chat_request.with_previous_response_id(response_id);
    }
    if let Some(store) = request.store {
        chat_request = chat_request.with_store(store);
    }
    Ok(chat_request)
}

/// 把 domain 消息编码为 genai 消息。
pub(crate) fn message_to_genai(message: &Message) -> Result<g::ChatMessage, ConversionError> {
    let (role, content, options) = match message {
        Message::System(message) => (
            g::ChatRole::System,
            g::MessageContent::from_parts(vec![g::ContentPart::Text(message.text().to_string())]),
            message.options(),
        ),
        Message::User(message) => (
            g::ChatRole::User,
            g::MessageContent::from_parts(
                message
                    .parts()
                    .iter()
                    .map(user_part_to_genai)
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            message.options(),
        ),
        Message::Assistant(message) => (
            g::ChatRole::Assistant,
            g::MessageContent::from_parts(
                message
                    .parts()
                    .iter()
                    .map(assistant_part_to_genai)
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            message.options(),
        ),
        Message::Tool(message) => (
            g::ChatRole::Tool,
            g::MessageContent::from_parts(
                message
                    .results()
                    .iter()
                    .map(|result| g::ContentPart::ToolResponse(tool_result_to_genai(result)))
                    .collect::<Vec<_>>(),
            ),
            message.options(),
        ),
    };

    Ok(g::ChatMessage {
        role,
        content,
        options: options.map(message_options_to_genai),
    })
}

/// 把 genai 消息解码为 domain 消息。
pub(crate) fn message_from_genai(message: g::ChatMessage) -> Result<Message, ConversionError> {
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
            let mut message = SystemMessage::new(texts.join("\n"));
            if let Some(options) = options {
                message = message.with_options(options);
            }
            Ok(Message::System(message))
        }
        g::ChatRole::User => {
            let mut parts = Vec::new();
            for part in message.content.into_parts() {
                parts.push(match part {
                    g::ContentPart::Text(text) => UserPart::Text(text),
                    g::ContentPart::Binary(binary) => UserPart::Binary(binary_from_genai(binary)),
                    g::ContentPart::Custom(part) => {
                        UserPart::Provider(provider_part_from_genai(part)?)
                    }
                    other => return Err(invalid_content("user", content_part_name(&other))),
                });
            }
            Ok(Message::User(UserMessage::try_from_parts(parts, options)?))
        }
        g::ChatRole::Assistant => {
            let mut parts = Vec::new();
            for part in message.content.into_parts() {
                parts.push(assistant_part_from_genai(part)?);
            }
            Ok(Message::Assistant(AssistantMessage::try_from_parts(
                parts, options,
            )?))
        }
        g::ChatRole::Tool => {
            let mut results = Vec::new();
            for part in message.content.into_parts() {
                match part {
                    g::ContentPart::ToolResponse(result) => {
                        results.push(tool_result_from_genai(result)?);
                    }
                    other => return Err(invalid_content("tool", content_part_name(&other))),
                }
            }
            Ok(Message::Tool(ToolMessage::try_from_results(
                results, options,
            )?))
        }
    }
}

/// 把 domain 响应解码为可持久化类型。
pub(crate) fn response_from_genai(
    response: g::ChatResponse,
) -> Result<ChatResponse, ConversionError> {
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

    let message = if parts.is_empty() {
        None
    } else {
        Some(AssistantMessage::try_from_parts(parts, None)?)
    };
    let mut chat_response = ChatResponse::from_output(message)
        .with_model(model_id_from_genai(response.model_iden))
        .with_provider_model(model_id_from_genai(response.provider_model_iden))
        .with_usage(usage_from_genai(response.usage));
    if let Some(stop_reason) = response.stop_reason {
        chat_response = chat_response.with_stop_reason(stop_reason_from_genai(stop_reason));
    }
    if let Some(raw_body) = response.captured_raw_body {
        chat_response = chat_response.with_raw_body(raw_body);
    }
    if let Some(response_id) = response.response_id {
        chat_response = chat_response.with_response_id(response_id);
    }
    Ok(chat_response)
}

/// 把 domain 响应编码为 genai 响应。
pub(crate) fn response_to_genai(
    response: ChatResponse,
) -> Result<g::ChatResponse, ConversionError> {
    let model_iden = response
        .model()
        .ok_or(ConversionError::MissingModelId)
        .and_then(model_id_to_genai)?;
    let provider_model_iden = response
        .provider_model()
        .map(model_id_to_genai)
        .transpose()?
        .unwrap_or_else(|| model_iden.clone());
    let parts = match response.message() {
        Some(message) => message
            .parts()
            .iter()
            .map(assistant_part_to_genai)
            .collect::<Result<Vec<_>, _>>()?,
        None => Vec::new(),
    };
    let content = g::MessageContent::from_parts(parts);

    Ok(g::ChatResponse {
        content,
        reasoning_content: None,
        model_iden,
        provider_model_iden,
        stop_reason: response
            .stop_reason()
            .map(|stop_reason| stop_reason_to_genai(stop_reason.clone())),
        usage: usage_to_genai(response.usage().clone()),
        captured_raw_body: response.raw_body().cloned(),
        response_id: response.response_id().map(str::to_string),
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
        g::ContentPart::ToolCall(call) => Ok(AssistantPart::ToolCall(tool_call_from_genai(call)?)),
        g::ContentPart::Custom(part) => {
            Ok(AssistantPart::Provider(provider_part_from_genai(part)?))
        }
        other => Err(invalid_content("assistant", content_part_name(&other))),
    }
}

fn binary_to_genai(binary: &Binary) -> g::Binary {
    g::Binary {
        content_type: binary.content_type().to_string(),
        source: match binary.source() {
            BinarySource::Url(url) => g::BinarySource::Url(url.clone()),
            BinarySource::Base64(data) => g::BinarySource::Base64(data.clone().into()),
        },
        name: binary.name().map(str::to_string),
    }
}

fn binary_from_genai(binary: g::Binary) -> Binary {
    match binary.source {
        g::BinarySource::Url(url) => Binary::from_url(binary.content_type, url, binary.name),
        g::BinarySource::Base64(data) => {
            Binary::from_base64(binary.content_type, data.to_string(), binary.name)
        }
    }
}

fn tool_call_to_genai(call: &ToolCall) -> g::ToolCall {
    g::ToolCall {
        call_id: call.call_id().to_string(),
        fn_name: call.name().to_string(),
        fn_arguments: call.arguments().clone(),
        thought_signatures: call.thought_signatures().map(|values| values.to_vec()),
    }
}

fn tool_call_from_genai(call: g::ToolCall) -> Result<ToolCall, ConversionError> {
    Ok(
        ToolCall::new(call.call_id, call.fn_name, call.fn_arguments)?
            .with_thought_signatures(call.thought_signatures),
    )
}

fn tool_result_to_genai(result: &ToolResult) -> g::ToolResponse {
    g::ToolResponse {
        call_id: result.call_id().to_string(),
        fn_name: result.name().map(str::to_string),
        content: result.content().to_string(),
    }
}

fn tool_result_from_genai(result: g::ToolResponse) -> Result<ToolResult, ConversionError> {
    Ok(ToolResult::new(
        result.call_id,
        result.fn_name,
        result.content,
        ToolResultStatus::Success,
    )?)
}

fn provider_part_to_genai(part: &ProviderPart) -> Result<g::CustomPart, ConversionError> {
    let model_iden = match (part.provider(), part.model()) {
        (None, None) => None,
        (Some(provider), Some(model)) => {
            let adapter = AdapterKind::from_lower_str(provider)
                .ok_or_else(|| ConversionError::UnknownProvider(provider.to_string()))?;
            Some(ModelIden::new(adapter, model.to_string()))
        }
        (None, Some(model)) => return Err(ConversionError::MissingProvider(model.to_string())),
        (Some(provider), None) => return Err(ConversionError::MissingModel(provider.to_string())),
    };
    Ok(g::CustomPart {
        model_iden,
        data: part.data().clone(),
    })
}

fn provider_part_from_genai(part: g::CustomPart) -> Result<ProviderPart, ConversionError> {
    let provider = part
        .model_iden
        .as_ref()
        .map(|model| model.adapter_kind.as_lower_str().to_string());
    let model = part
        .model_iden
        .as_ref()
        .map(|model| model.model_name.to_string());
    Ok(ProviderPart::try_from_parts(provider, model, part.data)?)
}

fn tool_spec_to_genai(spec: &ToolSpec) -> Result<g::Tool, ConversionError> {
    let name = match spec.name() {
        ToolName::WebSearch => g::ToolName::WebSearch,
        ToolName::Custom(name) => g::ToolName::Custom(name.clone()),
    };
    let config = spec.provider_config().map(|value| {
        if matches!(spec.name(), ToolName::WebSearch) {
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
        description: spec.description().map(str::to_string),
        schema: spec.schema().cloned(),
        custom_format: spec.custom_format().cloned(),
        strict: spec.strict(),
        config,
        cache_control: spec.cache_control().map(cache_control_to_genai),
        eager_input_streaming: spec.eager_input_streaming(),
    })
}

fn tool_spec_from_genai(spec: g::Tool) -> Result<ToolSpec, ConversionError> {
    let mut tool_spec = ToolSpec::try_new(match spec.name {
        g::ToolName::WebSearch => ToolName::WebSearch,
        g::ToolName::Custom(name) => ToolName::Custom(name),
    })?;
    if let Some(description) = spec.description {
        tool_spec = tool_spec.with_description(description);
    }
    if let Some(schema) = spec.schema {
        tool_spec = tool_spec.with_schema(schema);
    }
    if let Some(custom_format) = spec.custom_format {
        tool_spec = tool_spec.with_custom_format(custom_format);
    }
    if let Some(strict) = spec.strict {
        tool_spec = tool_spec.with_strict(strict);
    }
    if let Some(config) = spec.config {
        let provider_config = match config {
            g::ToolConfig::WebSearch(config) => serde_json::to_value(config).ok(),
            g::ToolConfig::Custom(value) => Some(value),
        };
        if let Some(provider_config) = provider_config {
            tool_spec = tool_spec.with_provider_config(provider_config);
        }
    }
    if let Some(cache_control) = spec.cache_control {
        tool_spec = tool_spec.with_cache_control(cache_control_from_genai(cache_control));
    }
    if let Some(eager_input_streaming) = spec.eager_input_streaming {
        tool_spec = tool_spec.with_eager_input_streaming(eager_input_streaming);
    }
    Ok(tool_spec)
}

fn message_options_to_genai(options: &MessageOptions) -> g::MessageOptions {
    g::MessageOptions {
        cache_control: options.cache_control().map(cache_control_to_genai),
    }
}

fn message_options_from_genai(options: g::MessageOptions) -> MessageOptions {
    MessageOptions::new(options.cache_control.map(cache_control_from_genai))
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

fn token_count(value: Option<i32>) -> Option<TokenCount> {
    value.and_then(|value| u32::try_from(value).ok())
}

fn token_count_to_genai(value: Option<TokenCount>) -> Option<i32> {
    value.and_then(|value| i32::try_from(value).ok())
}

fn usage_from_genai(usage: g::Usage) -> Usage {
    Usage {
        prompt_tokens: token_count(usage.prompt_tokens),
        prompt_tokens_details: usage
            .prompt_tokens_details
            .map(|details| PromptTokensDetails {
                cache_creation_tokens: token_count(details.cache_creation_tokens),
                cache_creation_details: details.cache_creation_details.map(|details| {
                    domain::CacheCreationDetails {
                        ephemeral_5m_tokens: token_count(details.ephemeral_5m_tokens),
                        ephemeral_1h_tokens: token_count(details.ephemeral_1h_tokens),
                    }
                }),
                cached_tokens: token_count(details.cached_tokens),
                audio_tokens: token_count(details.audio_tokens),
            }),
        completion_tokens: token_count(usage.completion_tokens),
        completion_tokens_details: usage.completion_tokens_details.map(|details| {
            CompletionTokensDetails {
                accepted_prediction_tokens: token_count(details.accepted_prediction_tokens),
                rejected_prediction_tokens: token_count(details.rejected_prediction_tokens),
                reasoning_tokens: token_count(details.reasoning_tokens),
                audio_tokens: token_count(details.audio_tokens),
            }
        }),
        total_tokens: token_count(usage.total_tokens),
    }
}

fn usage_to_genai(usage: Usage) -> g::Usage {
    g::Usage {
        prompt_tokens: token_count_to_genai(usage.prompt_tokens),
        prompt_tokens_details: usage
            .prompt_tokens_details
            .map(|details| g::PromptTokensDetails {
                cache_creation_tokens: token_count_to_genai(details.cache_creation_tokens),
                cache_creation_details: details.cache_creation_details.map(|details| {
                    g::CacheCreationDetails {
                        ephemeral_5m_tokens: token_count_to_genai(details.ephemeral_5m_tokens),
                        ephemeral_1h_tokens: token_count_to_genai(details.ephemeral_1h_tokens),
                    }
                }),
                cached_tokens: token_count_to_genai(details.cached_tokens),
                audio_tokens: token_count_to_genai(details.audio_tokens),
            }),
        completion_tokens: token_count_to_genai(usage.completion_tokens),
        completion_tokens_details: usage.completion_tokens_details.map(|details| {
            g::CompletionTokensDetails {
                accepted_prediction_tokens: token_count_to_genai(
                    details.accepted_prediction_tokens,
                ),
                rejected_prediction_tokens: token_count_to_genai(
                    details.rejected_prediction_tokens,
                ),
                reasoning_tokens: token_count_to_genai(details.reasoning_tokens),
                audio_tokens: token_count_to_genai(details.audio_tokens),
            }
        }),
        total_tokens: token_count_to_genai(usage.total_tokens),
    }
}

#[cfg(test)]
mod tests {
    use genai::adapter::AdapterKind;
    use genai::chat as g;
    use serde_json::json;

    use super::*;
    use crate::domain::conversation::{
        Binary, CacheControl, MessageOptions, ModelId, ProviderPart, StopReason, ToolName,
        ToolSpec, Usage, UserMessage,
    };

    fn sample_request() -> ChatRequest {
        let call = ToolCall::new("call_1", "echo", json!({"text": "hi"}))
            .unwrap()
            .with_thought_signatures(Some(vec!["call-signature".to_string()]));
        let result = ToolResult::success(&call, "ok");
        let assistant = AssistantMessage::from_reasoning("thinking")
            .with_thought_signature("part-signature")
            .try_with_tool_call(call)
            .unwrap()
            .with_provider_part(
                ProviderPart::with_model(
                    "openai",
                    "gpt-test",
                    json!({"type": "custom", "value": 1}),
                )
                .unwrap(),
            )
            .with_options(MessageOptions::from(CacheControl::Ephemeral1h));
        let user = UserMessage::from_text("hello").with_binary(Binary::from_base64(
            "image/png",
            "abc123",
            Some("image.png".to_string()),
        ));

        ChatRequest::new(vec![
            Message::system("system prompt"),
            Message::user_message(user),
            Message::Assistant(assistant),
            Message::from(result),
        ])
        .with_tools(vec![
            ToolSpec::try_new(ToolName::Custom("echo".to_string()))
                .unwrap()
                .with_description("echo input")
                .with_schema(json!({"type": "object"}))
                .with_strict(true)
                .with_provider_config(json!({"mode": "fast"}))
                .with_cache_control(CacheControl::Ephemeral)
                .with_eager_input_streaming(true),
        ])
        .unwrap()
        .with_previous_response_id("resp_previous")
        .with_store(true)
    }

    fn genai_response(content: g::MessageContent, reasoning: Option<&str>) -> g::ChatResponse {
        let model = genai::ModelIden::new(AdapterKind::OpenAI, "test-model");
        g::ChatResponse {
            content,
            reasoning_content: reasoning.map(str::to_string),
            model_iden: model.clone(),
            provider_model_iden: model,
            stop_reason: None,
            usage: g::Usage::default(),
            captured_raw_body: None,
            response_id: None,
        }
    }

    #[test]
    fn request_roundtrips_through_genai_without_semantic_loss() {
        let request = sample_request();

        let encoded = request_to_genai(&request).unwrap();
        let decoded = request_from_genai(encoded).unwrap();

        assert_eq!(decoded, request);
    }

    #[test]
    fn provider_hints_preserve_flat_json_shape() {
        let value = serde_json::to_value(sample_request()).unwrap();

        assert_eq!(value["previous_response_id"], "resp_previous");
        assert_eq!(value["store"], true);
        assert_eq!(
            value["tools"][0]["provider_config"],
            json!({"mode": "fast"})
        );
        assert_eq!(value["tools"][0]["cache_control"], "ephemeral");
        assert_eq!(value["tools"][0]["eager_input_streaming"], true);
    }

    #[test]
    fn web_search_tool_config_roundtrips() {
        let request = ChatRequest::new(vec![Message::user("search")])
            .with_tools(vec![
                ToolSpec::try_new(ToolName::WebSearch)
                    .unwrap()
                    .with_provider_config(json!({
                        "max_uses": 3,
                        "allowed_domains": ["example.com"]
                    })),
            ])
            .unwrap();

        let encoded = request_to_genai(&request).unwrap();
        let decoded = request_from_genai(encoded).unwrap();

        assert_eq!(decoded, request);
    }

    #[test]
    fn response_roundtrips_through_genai_without_semantic_loss() {
        let call = ToolCall::new("call_1", "echo", json!({"text": "hi"})).unwrap();
        let response = ChatResponse::new(
            AssistantMessage::from_text("answer")
                .with_reasoning("reasoning")
                .try_with_tool_call(call)
                .unwrap(),
        )
        .with_model(ModelId {
            provider: "openai".to_string(),
            model: "gpt-test".to_string(),
        })
        .with_provider_model(ModelId {
            provider: "openai".to_string(),
            model: "gpt-test-2026".to_string(),
        })
        .with_stop_reason(StopReason::MaxTokens("length".to_string()))
        .with_usage(Usage {
            prompt_tokens: Some(10),
            prompt_tokens_details: None,
            completion_tokens: Some(5),
            completion_tokens_details: None,
            total_tokens: Some(15),
        })
        .with_raw_body(json!({"id": "raw"}))
        .with_response_id("resp_1");

        let encoded = response_to_genai(response.clone()).unwrap();
        let decoded = response_from_genai(encoded).unwrap();

        assert_eq!(decoded, response);
    }

    #[test]
    fn tool_result_error_status_is_not_representable_in_genai() {
        let call = ToolCall::new("call_1", "echo", json!({})).unwrap();
        let result = ToolResult::failure(&call, "disk full");
        let request = ChatRequest::new(vec![Message::from(result)]);

        let decoded = request_from_genai(request_to_genai(&request).unwrap()).unwrap();
        let results = decoded.messages()[0].tool_results();

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].content(), "disk full");
        assert_eq!(results[0].status(), ToolResultStatus::Success);
    }

    #[test]
    fn provider_part_with_unknown_provider_is_an_explicit_error() {
        let request = ChatRequest::new(vec![Message::user_message(
            UserMessage::from_provider_part(
                ProviderPart::with_model("unknown-provider", "model", json!({"type": "custom"}))
                    .unwrap(),
            ),
        )]);

        let error = request_to_genai(&request).unwrap_err();

        assert_eq!(
            error,
            ConversionError::UnknownProvider("unknown-provider".to_string())
        );
    }

    #[test]
    fn assistant_binary_is_an_explicit_conversion_error() {
        let message = g::ChatMessage {
            role: g::ChatRole::Assistant,
            content: g::MessageContent::from_parts(vec![g::ContentPart::Binary(g::Binary {
                content_type: "image/png".to_string(),
                source: g::BinarySource::Url("https://example.com/image.png".to_string()),
                name: None,
            })]),
            options: None,
        };

        let error = message_from_genai(message).unwrap_err();

        assert_eq!(
            error,
            ConversionError::InvalidRoleContent {
                role: "assistant",
                content: "binary",
            }
        );
    }

    #[test]
    fn empty_response_is_representable() {
        let response = genai_response(g::MessageContent::from_parts(vec![]), None);
        let decoded = response_from_genai(response).unwrap();

        assert!(decoded.message().is_none());
        let turn = decoded.into_turn().unwrap();
        assert!(turn.is_empty());
        assert!(!turn.requires_tool_execution());
        assert!(turn.texts().is_empty());
    }

    #[test]
    fn response_reasoning_is_normalized_only_once() {
        let text_only = genai_response(g::MessageContent::from_text("answer"), Some("thinking"));
        let decoded = response_from_genai(text_only).unwrap();
        assert_eq!(decoded.texts(), vec!["answer"]);
        assert_eq!(
            decoded.message().and_then(AssistantMessage::reasoning),
            Some("thinking")
        );
        assert_eq!(
            serde_json::to_value(decoded.message()).unwrap(),
            json!({
                "parts": [
                    {"type": "text", "value": "answer"},
                    {"type": "reasoning", "value": "thinking"}
                ]
            })
        );

        let with_reasoning = genai_response(
            g::MessageContent::from_parts(vec![
                g::ContentPart::Text("answer".to_string()),
                g::ContentPart::ReasoningContent("thinking".to_string()),
            ]),
            Some("thinking"),
        );
        let decoded = response_from_genai(with_reasoning).unwrap();
        assert_eq!(decoded.texts(), vec!["answer"]);
        assert_eq!(
            decoded.message().and_then(AssistantMessage::reasoning),
            Some("thinking")
        );
        assert_eq!(
            serde_json::to_value(decoded.message()).unwrap(),
            json!({
                "parts": [
                    {"type": "text", "value": "answer"},
                    {"type": "reasoning", "value": "thinking"}
                ]
            })
        );
    }
}
