//! 角色内容块、二进制内容与 provider opaque 内容。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::error::ConversationError;
use super::tool::ToolCall;

/// 用户消息中的内容块。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub(crate) enum UserPart {
    /// 普通文本。
    Text(String),
    /// 二进制内容。
    Binary(Binary),
    /// 无法归一化的 provider 内容，仅原样透传。
    Provider(ProviderPart),
}

/// assistant 消息中的内容块。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub(crate) enum AssistantPart {
    /// 普通文本。
    Text(String),
    /// 可读推理内容。
    Reasoning(String),
    /// 需要原样回放的 thought signature。
    ThoughtSignature(String),
    /// 模型发起的工具调用。
    ToolCall(ToolCall),
    /// 无法归一化的 provider 内容，仅原样透传。
    Provider(ProviderPart),
}
/// 二进制内容。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binary {
    /// MIME 类型，例如 `image/png`。
    content_type: String,
    /// 二进制来源。
    source: BinarySource,
    /// 可选文件名。
    name: Option<String>,
}

impl Binary {
    /// 使用 base64 内容创建。
    pub fn from_base64(
        content_type: impl Into<String>,
        data: impl Into<String>,
        name: Option<String>,
    ) -> Self {
        Self {
            content_type: content_type.into(),
            source: BinarySource::Base64(data.into()),
            name,
        }
    }

    /// 使用 URL 创建。
    pub fn from_url(
        content_type: impl Into<String>,
        url: impl Into<String>,
        name: Option<String>,
    ) -> Self {
        Self {
            content_type: content_type.into(),
            source: BinarySource::Url(url.into()),
            name,
        }
    }

    /// MIME 类型。
    pub fn content_type(&self) -> &str {
        &self.content_type
    }

    /// 二进制来源。
    pub fn source(&self) -> &BinarySource {
        &self.source
    }

    /// 可选文件名。
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

/// 二进制内容来源。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum BinarySource {
    /// 远程 URL。
    Url(String),
    /// base64 编码数据。
    Base64(String),
}
/// 无法归一化的 provider 内容。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ProviderPartRepr")]
pub struct ProviderPart {
    /// 产生该内容的 provider/adapter 标识。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
    /// 产生该内容的模型名称。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    /// 原始结构化内容。
    data: Value,
}

impl ProviderPart {
    /// 创建不绑定模型标识的 provider opaque 内容。
    pub fn new(data: Value) -> Self {
        Self {
            provider: None,
            model: None,
            data,
        }
    }

    /// 创建绑定 provider/model 的 opaque 内容。
    pub fn with_model(
        provider: impl Into<String>,
        model: impl Into<String>,
        data: Value,
    ) -> Result<Self, ConversationError> {
        Self::try_from_parts(Some(provider.into()), Some(model.into()), data)
    }

    /// 产生该内容的 provider/adapter 标识。
    pub fn provider(&self) -> Option<&str> {
        self.provider.as_deref()
    }

    /// 产生该内容的模型名称。
    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    /// 原始结构化内容。
    pub fn data(&self) -> &Value {
        &self.data
    }

    pub(crate) fn try_from_parts(
        provider: Option<String>,
        model: Option<String>,
        data: Value,
    ) -> Result<Self, ConversationError> {
        match (&provider, &model) {
            (None, None) => {}
            (Some(provider), Some(model))
                if !provider.trim().is_empty() && !model.trim().is_empty() => {}
            _ => return Err(ConversationError::IncompleteProviderModel),
        }
        Ok(Self {
            provider,
            model,
            data,
        })
    }
}

#[derive(Deserialize)]
struct ProviderPartRepr {
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    model: Option<String>,
    data: Value,
}

impl TryFrom<ProviderPartRepr> for ProviderPart {
    type Error = ConversationError;

    fn try_from(value: ProviderPartRepr) -> Result<Self, Self::Error> {
        Self::try_from_parts(value.provider, value.model, value.data)
    }
}
