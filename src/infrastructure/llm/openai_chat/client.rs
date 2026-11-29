use async_openai::{Client, config::OpenAIConfig, error::OpenAIError};
use async_trait::async_trait;
use secrecy::{ExposeSecret, SecretString};

use crate::domain::llm::{LanguageModel, LlmError, ModelRequest, ModelResponse};

use super::{OpenAiChatCodec, OpenAiChatProfile};

/// 基于 async-openai 的 OpenAI Chat Completions 适配器。
pub struct OpenAiChatModel {
    client: Client<OpenAIConfig>,
    model: String,
    codec: OpenAiChatCodec,
}

impl OpenAiChatModel {
    /// 创建适配器。
    ///
    /// `base_url` 为空时使用 async-openai 的默认地址。
    pub fn new(api_key: SecretString, base_url: &str, model: impl Into<String>) -> Self {
        Self::with_profile(api_key, base_url, model, OpenAiChatProfile::default())
    }

    /// 使用指定 Provider Profile 创建适配器。
    pub fn with_profile(
        api_key: SecretString,
        base_url: &str,
        model: impl Into<String>,
        profile: OpenAiChatProfile,
    ) -> Self {
        let mut config = OpenAIConfig::new().with_api_key(api_key.expose_secret());
        if !base_url.is_empty() {
            config = config.with_api_base(base_url);
        }
        Self {
            client: Client::with_config(config),
            model: model.into(),
            codec: OpenAiChatCodec::with_profile(profile),
        }
    }
}

#[async_trait]
impl LanguageModel for OpenAiChatModel {
    async fn complete(&self, request: &ModelRequest) -> Result<ModelResponse, LlmError> {
        let encoded = self.codec.encode_request(&self.model, request)?;
        for warning in &encoded.report.warnings {
            tracing::warn!(
                code = %warning.code,
                item_id = ?warning.item_id,
                action = ?warning.action,
                "{}",
                warning.message
            );
        }
        let wire_response = self
            .client
            .chat()
            .create(encoded.wire)
            .await
            .map_err(map_error)?;
        self.codec.decode_response(wire_response)
    }
}

fn map_error(error: OpenAIError) -> LlmError {
    match error {
        OpenAIError::Reqwest(error) => {
            if error.is_timeout() {
                LlmError::Timeout(error.to_string())
            } else {
                LlmError::Transport(error.to_string())
            }
        }
        OpenAIError::ApiError(error) => {
            let code = error.code.as_deref().unwrap_or_default();
            let kind = error.r#type.as_deref().unwrap_or_default();
            let message = error.to_string();
            if code.contains("invalid_api_key")
                || code.contains("authentication")
                || kind.contains("authentication")
            {
                LlmError::Authentication(message)
            } else if code.contains("rate_limit") || kind.contains("rate_limit") {
                LlmError::RateLimited(message)
            } else if kind.contains("invalid_request") {
                let lower = message.to_lowercase();
                if lower.contains("tool_choice")
                    && (lower.contains("thinking") || lower.contains("reasoning"))
                {
                    LlmError::Unsupported(message)
                } else {
                    LlmError::InvalidRequest(message)
                }
            } else {
                LlmError::Provider(message)
            }
        }
        OpenAIError::JSONDeserialize(error, content) => LlmError::Provider(format!(
            "failed to decode response: {error}; body: {content}"
        )),
        OpenAIError::InvalidArgument(message) => LlmError::InvalidRequest(message),
        OpenAIError::FileSaveError(message) | OpenAIError::FileReadError(message) => {
            LlmError::Provider(message)
        }
        OpenAIError::StreamError(error) => LlmError::Transport(error.to_string()),
    }
}
