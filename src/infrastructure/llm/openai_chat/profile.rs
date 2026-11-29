//! OpenAI Chat 协议上的模型与厂商差异。

/// 推理 Item 在 OpenAI Chat 请求中的回放策略。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReasoningReplayPolicy {
    /// 无法回放时直接报错。
    #[default]
    Error,
    /// 丢弃推理 Item 并记录转换警告。
    WarnAndDrop,
}

/// OpenAI Chat Codec 的 Provider Profile。
///
/// Profile 只描述协议之上的模型/厂商差异；基础 wire 结构由 Codec 负责。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenAiChatProfile {
    /// 例如 `openai`、`deepseek`、`ollama`。
    pub provider: String,
    /// 固定为 `chat_completions`。
    pub protocol: String,
    /// 推理 Item 的回放策略。
    pub reasoning_replay: ReasoningReplayPolicy,
}

impl Default for OpenAiChatProfile {
    fn default() -> Self {
        Self {
            provider: "openai".to_string(),
            protocol: "chat_completions".to_string(),
            reasoning_replay: ReasoningReplayPolicy::Error,
        }
    }
}

impl OpenAiChatProfile {
    /// 创建指定 provider 的 Profile。
    pub fn new(provider: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            ..Self::default()
        }
    }

    /// 设置推理回放策略。
    pub fn with_reasoning_replay(mut self, policy: ReasoningReplayPolicy) -> Self {
        self.reasoning_replay = policy;
        self
    }
}
