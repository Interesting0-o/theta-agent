//! provider 专有元数据；对上层保持 opaque。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::options::CacheControl;

/// 请求侧的 provider 专有元数据。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct ProviderRequestHints {
    /// provider 服务端会话续接 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_response_id: Option<String>,
    /// 是否要求 provider 存储响应。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    store: Option<bool>,
}

impl ProviderRequestHints {
    pub(crate) fn with_previous_response_id(mut self, response_id: impl Into<String>) -> Self {
        self.previous_response_id = Some(response_id.into());
        self
    }

    pub(crate) fn with_store(mut self, store: bool) -> Self {
        self.store = Some(store);
        self
    }

    pub(crate) fn previous_response_id(&self) -> Option<&str> {
        self.previous_response_id.as_deref()
    }

    pub(crate) fn store(&self) -> Option<bool> {
        self.store
    }
}

/// 工具声明侧的 provider 专有元数据。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct ToolProviderHints {
    /// provider-native freeform 工具格式。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    custom_format: Option<Value>,
    /// provider 特有工具配置。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider_config: Option<Value>,
    /// prompt cache 控制。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cache_control: Option<CacheControl>,
    /// Anthropic fine-grained tool streaming。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    eager_input_streaming: Option<bool>,
}

impl ToolProviderHints {
    pub(crate) fn with_custom_format(mut self, custom_format: Value) -> Self {
        self.custom_format = Some(custom_format);
        self
    }

    pub(crate) fn with_provider_config(mut self, provider_config: Value) -> Self {
        self.provider_config = Some(provider_config);
        self
    }

    pub(crate) fn with_cache_control(mut self, cache_control: CacheControl) -> Self {
        self.cache_control = Some(cache_control);
        self
    }

    pub(crate) fn with_eager_input_streaming(mut self, eager: bool) -> Self {
        self.eager_input_streaming = Some(eager);
        self
    }

    pub(crate) fn custom_format(&self) -> Option<&Value> {
        self.custom_format.as_ref()
    }

    pub(crate) fn provider_config(&self) -> Option<&Value> {
        self.provider_config.as_ref()
    }

    pub(crate) fn cache_control(&self) -> Option<CacheControl> {
        self.cache_control
    }

    pub(crate) fn eager_input_streaming(&self) -> Option<bool> {
        self.eager_input_streaming
    }
}

/// 响应侧的 provider 专有元数据。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct ProviderResponseHints {
    /// 原始响应体，仅用于排障和回放。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    raw_body: Option<Value>,
    /// provider 服务端会话 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    response_id: Option<String>,
}

impl ProviderResponseHints {
    pub(crate) fn with_raw_body(mut self, raw_body: Value) -> Self {
        self.raw_body = Some(raw_body);
        self
    }

    pub(crate) fn with_response_id(mut self, response_id: impl Into<String>) -> Self {
        self.response_id = Some(response_id.into());
        self
    }

    pub(crate) fn raw_body(&self) -> Option<&Value> {
        self.raw_body.as_ref()
    }

    pub(crate) fn response_id(&self) -> Option<&str> {
        self.response_id.as_deref()
    }
}
