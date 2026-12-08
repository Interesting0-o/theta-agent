//! LLM 应用服务。
//!
//! 传输实现位于 `infrastructure::genai_adapter`；本服务只依赖 domain
//! [`ChatModel`] 端口，负责调用前的上下文校验以及后续的超时、重试和限流
//! 策略。

use std::sync::Arc;

use secrecy::SecretString;

use crate::config::{Config, config};
use crate::domain::conversation::{
    ChatModel, ChatModelError, ChatRequest, ChatResponse, ContextValidator,
};
use crate::infrastructure::genai_adapter::{GenaiChatModel, GenaiConfig};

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

/// 在模型端口上叠加校验与策略的 LLM 应用服务。
pub struct LlmService {
    model: Arc<dyn ChatModel>,
    validator: ContextValidator,
}

impl LlmService {
    /// 读取全局配置并创建服务。
    pub fn new() -> Result<Self, ChatModelError> {
        Self::with_config(LlmConfig::from_global(config()))
    }

    /// 使用显式配置创建服务。
    ///
    /// 测试或需要多模型路由的调用方可以独立构造 [`LlmConfig`]，不依赖全局
    /// 配置。
    pub fn with_config(config: LlmConfig) -> Result<Self, ChatModelError> {
        let model = GenaiChatModel::with_config(GenaiConfig {
            api_key: config.api_key,
            base_url: config.base_url,
            model: config.model,
            provider: config.provider,
        })?;
        Ok(Self::with_model(Arc::new(model)))
    }

    /// 使用外部模型端口创建服务。
    ///
    /// 测试或需要替换 transport 的调用方可以注入自定义 [`ChatModel`]。
    pub fn with_model(model: Arc<dyn ChatModel>) -> Self {
        Self {
            model,
            validator: ContextValidator,
        }
    }
}

#[async_trait::async_trait]
impl ChatModel for LlmService {
    /// 校验 domain 上下文后委托给模型端口。
    async fn complete(&self, request: ChatRequest) -> Result<ChatResponse, ChatModelError> {
        self.validator.validate(request.messages())?;
        self.model.complete(request).await
    }
}
