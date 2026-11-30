//! 基于 genai 的薄模型封装。
//!
//! 这里不定义第二套上下文模型，也不做协议转换：theta 的会话和事件直接使用
//! genai 的 `ChatMessage`、`ChatRequest`、`ChatResponse`。该封装只负责配置
//! 注入、provider 解析和测试替换。

use async_trait::async_trait;
use genai::adapter::AdapterKind;
use genai::chat::{ChatRequest, ChatResponse};
use genai::resolver::{AuthData, Endpoint, ProviderConfig};
use genai::{Client, ModelIden, ModelSpec};
use secrecy::{ExposeSecret, SecretString};

use crate::domain::llm::ChatModel;

/// 基于 genai 的 [`ChatModel`] 实现。
pub struct GenaiModel {
    client: Client,
    model: ModelIden,
}

impl GenaiModel {
    /// 创建适配器。
    ///
    /// `provider` 接受 genai 的 adapter kind（如 `openai`、`anthropic`、`gemini`、
    /// `ollama`、`deepseek`）；空值按 `openai` 处理。`base_url` 为空时使用
    /// genai 的默认端点。`api_key` 为空时会发送空 Bearer，兼容不校验 key 的
    /// 本地 OpenAI-compatible 服务。
    pub fn new(
        api_key: SecretString,
        base_url: &str,
        model: impl Into<String>,
        provider: &str,
    ) -> genai::Result<Self> {
        let adapter_kind = resolve_adapter_kind(provider)?;
        let model = ModelIden::new(adapter_kind, model.into());
        let auth = AuthData::from_single(api_key.expose_secret());
        let provider_config = if base_url.is_empty() {
            ProviderConfig::from_auth(auth)
        } else {
            ProviderConfig::from((Endpoint::from_owned(normalize_base_url(base_url)), auth))
        };
        let client = Client::builder()
            .with_adapter_kind(adapter_kind)
            .append_provider_config(adapter_kind, provider_config)
            .build()?;
        Ok(Self { client, model })
    }
}

#[async_trait]
impl ChatModel for GenaiModel {
    async fn complete(&self, request: ChatRequest) -> genai::Result<ChatResponse> {
        self.client
            .exec_chat(ModelSpec::Iden(self.model.clone()), request, None)
            .await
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
