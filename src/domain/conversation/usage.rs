//! token 用量与缓存明细。

use serde::{Deserialize, Serialize};

/// token 数。
pub type TokenCount = u32;

/// token 用量。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// 输入 token 数。
    #[serde(default)]
    pub prompt_tokens: Option<TokenCount>,
    /// 输入 token 明细。
    #[serde(default)]
    pub prompt_tokens_details: Option<PromptTokensDetails>,
    /// 输出 token 数。
    #[serde(default)]
    pub completion_tokens: Option<TokenCount>,
    /// 输出 token 明细。
    #[serde(default)]
    pub completion_tokens_details: Option<CompletionTokensDetails>,
    /// 总 token 数。
    #[serde(default)]
    pub total_tokens: Option<TokenCount>,
}

/// 输入 token 明细。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptTokensDetails {
    /// 写入缓存的 token。
    #[serde(default)]
    pub cache_creation_tokens: Option<TokenCount>,
    /// 按 TTL 拆分的缓存写入 token。
    #[serde(default)]
    pub cache_creation_details: Option<CacheCreationDetails>,
    /// 读取缓存的 token。
    #[serde(default)]
    pub cached_tokens: Option<TokenCount>,
    /// 音频输入 token。
    #[serde(default)]
    pub audio_tokens: Option<TokenCount>,
}

/// 缓存写入 token 明细。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheCreationDetails {
    /// 5 分钟缓存写入。
    #[serde(default)]
    pub ephemeral_5m_tokens: Option<TokenCount>,
    /// 1 小时缓存写入。
    #[serde(default)]
    pub ephemeral_1h_tokens: Option<TokenCount>,
}

/// 输出 token 明细。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionTokensDetails {
    /// 被接受的预测 token。
    #[serde(default)]
    pub accepted_prediction_tokens: Option<TokenCount>,
    /// 被拒绝的预测 token。
    #[serde(default)]
    pub rejected_prediction_tokens: Option<TokenCount>,
    /// 推理 token。
    #[serde(default)]
    pub reasoning_tokens: Option<TokenCount>,
    /// 音频输出 token。
    #[serde(default)]
    pub audio_tokens: Option<TokenCount>,
}
