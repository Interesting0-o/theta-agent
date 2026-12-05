//! 面向上游的模型调用契约。
//!
//! 上游只依赖 [`ChatModel`] 与本模块的 canonical 类型，不依赖具体 provider
//! 适配器或厂商错误类型。

use async_trait::async_trait;

use super::request::ChatRequest;
use super::response::ChatResponse;
use super::validator::ContextValidationError;

/// 一次模型补全的上游契约。
#[async_trait]
pub trait ChatModel: Send + Sync + 'static {
    /// 校验并执行一次模型补全。
    async fn complete(&self, request: ChatRequest) -> Result<ChatResponse, ChatModelError>;
}

/// 模型契约错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatModelError {
    /// 请求上下文不满足工具配对等结构约束，调用方不应重试。
    InvalidRequest(ContextValidationError),
    /// 请求内容无法在当前 provider 上表达，调用方不应原样重试。
    Unsupported(String),
    /// 模型服务暂时不可用。
    Unavailable {
        /// 调用方是否可以安全重试。
        retryable: bool,
        /// 面向调用方的错误文本。
        message: String,
    },
    /// 调用超时。
    Timeout,
    /// 调用被取消。
    Cancelled,
}

impl std::fmt::Display for ChatModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidRequest(error) => write!(f, "invalid chat request: {error}"),
            Self::Unsupported(message) => write!(f, "unsupported chat request: {message}"),
            Self::Unavailable { message, .. } => write!(f, "chat model unavailable: {message}"),
            Self::Timeout => f.write_str("chat model call timed out"),
            Self::Cancelled => f.write_str("chat model call was cancelled"),
        }
    }
}

impl std::error::Error for ChatModelError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidRequest(error) => Some(error),
            Self::Unsupported(_) | Self::Unavailable { .. } | Self::Timeout | Self::Cancelled => {
                None
            }
        }
    }
}

impl From<ContextValidationError> for ChatModelError {
    fn from(error: ContextValidationError) -> Self {
        Self::InvalidRequest(error)
    }
}

impl ChatModelError {
    /// 调用方是否可以安全重试。
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::Unavailable {
                retryable: true,
                ..
            } | Self::Timeout
        )
    }
}
