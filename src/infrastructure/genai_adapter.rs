//! 基于 genai 的 `ChatModel` 传输实现。
//!
//! 这里只负责 genai client 配置、domain ↔ genai 映射和错误归一化。上下文
//! 校验与后续重试/超时策略由 `service::llm::LlmService` 装饰。

use genai::adapter::AdapterKind;
use genai::resolver::{AuthData, Endpoint, ProviderConfig};
use genai::{Client, ModelIden, ModelSpec};
use secrecy::{ExposeSecret, SecretString};

use crate::domain::conversation::{ChatModel, ChatModelError, ChatRequest, ChatResponse};

use super::genai_mapping::{request_to_genai, response_from_genai};

/// genai 传输适配器的构造配置。
pub(crate) struct GenaiConfig {
    /// API key；本地无需鉴权的服务可以留空。
    pub(crate) api_key: SecretString,
    /// API 基础地址；空值使用 genai 默认端点。
    pub(crate) base_url: String,
    /// 模型名称。
    pub(crate) model: String,
    /// genai adapter kind；空值按 `openai` 处理。
    pub(crate) provider: String,
}

/// 基于 genai client 的模型传输实现。
pub(crate) struct GenaiChatModel {
    client: Client,
    model: ModelIden,
}

impl GenaiChatModel {
    /// 使用显式配置创建 genai 传输适配器。
    pub(crate) fn with_config(config: GenaiConfig) -> Result<Self, ChatModelError> {
        let adapter_kind = resolve_adapter_kind(&config.provider)?;
        let model = ModelIden::new(adapter_kind, config.model);
        let auth = AuthData::from_single(config.api_key.expose_secret());
        let provider_config = if config.base_url.is_empty() {
            ProviderConfig::from_auth(auth)
        } else {
            ProviderConfig::from((
                Endpoint::from_owned(normalize_base_url(&config.base_url)),
                auth,
            ))
        };
        let client = Client::builder()
            .with_adapter_kind(adapter_kind)
            .append_provider_config(adapter_kind, provider_config)
            .build()
            .map_err(client_error)?;
        Ok(Self { client, model })
    }
}

#[async_trait::async_trait]
impl ChatModel for GenaiChatModel {
    /// 映射请求并执行一次 genai 补全。
    ///
    /// 传输层不承担上下文策略；调用方应通过 `LlmService` 或等价装饰层先做
    /// 校验。
    async fn complete(&self, request: ChatRequest) -> Result<ChatResponse, ChatModelError> {
        let request = request_to_genai(&request)
            .map_err(|error| ChatModelError::Unsupported(error.to_string()))?;
        let response = self
            .client
            .exec_chat(ModelSpec::Iden(self.model.clone()), request, None)
            .await
            .map_err(chat_model_error)?;
        response_from_genai(response)
            .map_err(|error| ChatModelError::Unsupported(error.to_string()))
    }
}

fn client_error(error: genai::Error) -> ChatModelError {
    ChatModelError::Unavailable {
        retryable: false,
        message: error.to_string(),
    }
}

fn chat_model_error(error: genai::Error) -> ChatModelError {
    let retryable = error
        .status()
        .map(|status| {
            let status = status.as_u16();
            status == 408 || status == 429 || (500..600).contains(&status)
        })
        .unwrap_or(false);
    ChatModelError::Unavailable {
        retryable,
        message: error.to_string(),
    }
}

fn normalize_base_url(base_url: &str) -> String {
    let (path, suffix) = match base_url.find(['?', '#']) {
        Some(index) => (&base_url[..index], &base_url[index..]),
        None => (base_url, ""),
    };
    if path.ends_with('/') {
        format!("{path}{suffix}")
    } else {
        format!("{path}/{suffix}")
    }
}

fn resolve_adapter_kind(provider: &str) -> Result<AdapterKind, ChatModelError> {
    let lower = provider.trim().to_ascii_lowercase();
    let normalized = match lower.as_str() {
        "" | "openai-compatible" | "openai_chat" | "chat_completions" => "openai",
        "openai-responses" | "openai_responses" | "responses" => "openai_resp",
        "bedrock" => "bedrock_api",
        "claude" => "anthropic",
        "google" => "gemini",
        "openrouter" => "open_router",
        other => other,
    };
    AdapterKind::from_lower_str(normalized).ok_or_else(|| {
        ChatModelError::Unsupported(format!("unsupported chat model provider `{provider}`"))
    })
}
