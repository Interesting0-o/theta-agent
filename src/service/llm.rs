//! LLM 应用服务。
//!
//! 会话事实来源是 `domain::conversation` 的自有 IR；本服务在调用边界通过
//! `infrastructure::genai` 与 genai 类型互转。服务负责配置解析、上下文校验、
//! 模型调用以及后续的超时、重试和限流策略。

use genai::adapter::AdapterKind;
use genai::resolver::{AuthData, Endpoint, ProviderConfig};
use genai::{Client, ModelIden, ModelSpec};
use secrecy::{ExposeSecret, SecretString};

use crate::config::{Config, config};
use crate::domain::agent::validator::{ContextValidationError, ContextValidator};
use crate::domain::conversation::{ChatRequest, ChatResponse};
use crate::infrastructure::genai::{ConversionError, request_to_genai, response_from_genai};

/// LLM 服务配置。
#[derive(Clone)]
pub struct LlmConfig {
    /// API key；本地无需鉴权的服务可以留空。
    pub api_key: SecretString,
    /// API 基础地址；空值使用 genai 默认端点。
    pub base_url: String,
    /// 模型名称。
    pub model: String,
    /// genai adapter kind；空值按 `openai` 处理。
    pub provider: String,
}

impl LlmConfig {
    /// 从应用全局配置提取 LLM 相关字段。
    pub fn from_global(config: &Config) -> Self {
        Self {
            api_key: config.chat_model_api_key.clone(),
            base_url: config.chat_model_base_url.clone(),
            model: config.chat_model_name.clone(),
            provider: config.chat_model_provider.clone(),
        }
    }
}

/// LLM 服务错误。
#[derive(Debug)]
pub enum LlmServiceError {
    /// 请求上下文不满足工具配对等结构约束。
    InvalidContext(ContextValidationError),
    /// domain IR 与 genai 类型映射失败。
    Conversion(ConversionError),
    /// 模型调用失败。
    Model(genai::Error),
}

impl std::fmt::Display for LlmServiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidContext(error) => write!(f, "invalid chat context: {error}"),
            Self::Conversion(error) => write!(f, "chat conversion failed: {error}"),
            Self::Model(error) => write!(f, "chat model failed: {error}"),
        }
    }
}

impl std::error::Error for LlmServiceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidContext(error) => Some(error),
            Self::Conversion(error) => Some(error),
            Self::Model(error) => Some(error),
        }
    }
}

impl From<ContextValidationError> for LlmServiceError {
    fn from(error: ContextValidationError) -> Self {
        Self::InvalidContext(error)
    }
}

impl From<ConversionError> for LlmServiceError {
    fn from(error: ConversionError) -> Self {
        Self::Conversion(error)
    }
}

/// 封装 genai 调用与上下文校验的应用服务。
pub struct LlmService {
    client: Client,
    model: ModelIden,
    validator: ContextValidator,
}

impl LlmService {
    /// 读取全局配置并创建服务。
    pub fn new() -> genai::Result<Self> {
        Self::with_config(LlmConfig::from_global(config()))
    }

    /// 使用显式配置创建服务。
    ///
    /// 测试或需要多模型路由的调用方可以独立构造 [`LlmConfig`]，不依赖全局
    /// 配置。
    pub fn with_config(config: LlmConfig) -> genai::Result<Self> {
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
            .build()?;
        Ok(Self {
            client,
            model,
            validator: ContextValidator,
        })
    }

    /// 校验 domain 上下文、映射为 genai 请求并执行一次补全。
    pub async fn complete(&self, request: ChatRequest) -> Result<ChatResponse, LlmServiceError> {
        self.validator.validate(&request.messages)?;
        let request = request_to_genai(&request)?;
        let response = self
            .client
            .exec_chat(ModelSpec::Iden(self.model.clone()), request, None)
            .await
            .map_err(LlmServiceError::Model)?;
        Ok(response_from_genai(response)?)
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

fn resolve_adapter_kind(provider: &str) -> genai::Result<AdapterKind> {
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
        genai::Error::Internal(format!("unsupported chat model provider `{provider}`"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_url_is_normalized_for_path_joining() {
        assert_eq!(
            normalize_base_url("http://localhost:11434/v1"),
            "http://localhost:11434/v1/"
        );
        assert_eq!(
            normalize_base_url("http://localhost:11434/v1/"),
            "http://localhost:11434/v1/"
        );
        assert_eq!(
            normalize_base_url("https://host/v1?x=1"),
            "https://host/v1/?x=1"
        );
    }

    #[test]
    fn provider_aliases_map_to_adapter_kinds() {
        assert_eq!(resolve_adapter_kind("").unwrap(), AdapterKind::OpenAI);
        assert_eq!(
            resolve_adapter_kind("openai-compatible").unwrap(),
            AdapterKind::OpenAI
        );
        assert_eq!(
            resolve_adapter_kind("anthropic").unwrap(),
            AdapterKind::Anthropic
        );
        assert!(resolve_adapter_kind("unknown").is_err());
    }
}
