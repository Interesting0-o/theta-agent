//! 一次模型请求。

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::error::ConversationError;
use super::message::Message;
use super::provider::ProviderRequestHints;
use super::tool::ToolSpec;

/// 一次模型请求。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChatRequest {
    /// 有序会话消息，system 指令也是其中一条消息。
    #[serde(default)]
    messages: Vec<Message>,
    /// 本次请求可用的工具。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tools: Vec<ToolSpec>,
    /// provider 专有请求元数据。
    #[serde(default, flatten)]
    provider: ProviderRequestHints,
}

impl ChatRequest {
    /// 使用消息创建请求。
    pub fn new(messages: Vec<Message>) -> Self {
        Self {
            messages,
            ..Self::default()
        }
    }

    /// 创建只包含一条 user 消息的请求。
    pub fn from_user(content: impl Into<String>) -> Self {
        Self::new(vec![Message::user(content)])
    }

    /// 校验并设置工具列表；工具名称必须唯一。
    pub fn with_tools(mut self, tools: Vec<ToolSpec>) -> Result<Self, ConversationError> {
        let mut names = HashSet::with_capacity(tools.len());
        for tool in &tools {
            if !names.insert(tool.name().clone()) {
                return Err(ConversationError::DuplicateToolName(
                    tool.name().to_string(),
                ));
            }
        }
        self.tools = tools;
        Ok(self)
    }

    /// 设置服务端会话续接 ID。
    pub(crate) fn with_previous_response_id(mut self, response_id: impl Into<String>) -> Self {
        self.provider = self.provider.with_previous_response_id(response_id);
        self
    }

    /// 设置是否存储响应。
    pub(crate) fn with_store(mut self, store: bool) -> Self {
        self.provider = self.provider.with_store(store);
        self
    }

    /// 有序会话消息。
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// 本次请求可用的工具。
    pub fn tools(&self) -> &[ToolSpec] {
        &self.tools
    }

    pub(crate) fn provider(&self) -> &ProviderRequestHints {
        &self.provider
    }
}
