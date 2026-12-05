//! 带版本的会话持久化 wrapper。

use serde::{Deserialize, Serialize};

use super::error::ConversationError;
use super::message::Message;

/// 当前会话 IR 的 serde 版本。
pub const CONVERSATION_IR_VERSION: u32 = 1;

/// 带版本的会话持久化 wrapper。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "PersistedConversationRepr")]
pub struct PersistedConversation {
    /// 当前会话 IR 的 serde 版本。
    version: u32,
    /// 持久化的消息序列。
    messages: Vec<Message>,
}

impl PersistedConversation {
    /// 使用当前 IR 版本创建持久化 wrapper。
    pub fn new(messages: Vec<Message>) -> Self {
        Self {
            version: CONVERSATION_IR_VERSION,
            messages,
        }
    }

    /// 从指定版本的消息恢复，并在读取边界迁移到当前版本。
    pub fn from_version(version: u32, messages: Vec<Message>) -> Result<Self, ConversationError> {
        let messages = migrate(version, messages)?;
        Ok(Self {
            version: CONVERSATION_IR_VERSION,
            messages,
        })
    }

    /// 持久化 wrapper 的 IR 版本。
    pub fn version(&self) -> u32 {
        self.version
    }

    /// 持久化的消息序列。
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// 消费 wrapper 并返回消息序列。
    pub fn into_messages(self) -> Vec<Message> {
        self.messages
    }
}

#[derive(Deserialize)]
struct PersistedConversationRepr {
    version: u32,
    messages: Vec<Message>,
}

impl TryFrom<PersistedConversationRepr> for PersistedConversation {
    type Error = ConversationError;

    fn try_from(value: PersistedConversationRepr) -> Result<Self, Self::Error> {
        Self::from_version(value.version, value.messages)
    }
}

fn migrate(version: u32, messages: Vec<Message>) -> Result<Vec<Message>, ConversationError> {
    match version {
        CONVERSATION_IR_VERSION => Ok(messages),
        found => Err(ConversationError::UnsupportedVersion { found }),
    }
}
