//! 与厂商无关的会话中间表示。
//!
//! 该模块是 theta 持久化和事件使用的会话事实来源。厂商 SDK 类型只能出现在
//! `infrastructure::genai_adapter` / `genai_mapping`，不能进入这里。
//!
//! 消息按角色分型：角色只允许自己合法的内容类型，非法组合无法构造。
//!
//! 对外契约：
//! - [`ChatModel`] 是上游调用模型的端口，只暴露 canonical 请求/响应类型；
//! - [`ChatResponse`]、[`ModelTurn`]、[`ToolCallBatch`]、[`ToolResultBatch`] 是
//!   外层可依赖的语义类型；
//! - [`StateInvariant`] 校验运行中状态，[`SendableContext`] 校验出站上下文；
//! - provider 专有元数据不对外暴露，只由适配器在 ACL 内部读写；
//! - `infrastructure::genai_adapter` 是 [`ChatModel`] 的实现，`genai_mapping` 负责 wire 映射；二者都不是外层契约。

mod contract;
mod error;
mod message;
mod options;
mod part;
mod persisted;
mod provider;
mod request;
mod response;
mod tool;
mod transaction;
mod turn;
mod usage;
mod validator;

pub use contract::{ChatModel, ChatModelError};
pub use error::ConversationError;
pub use message::{AssistantMessage, Message, Role, SystemMessage, ToolMessage, UserMessage};
pub use options::{CacheControl, MessageOptions};
pub use part::{Binary, BinarySource, ProviderPart};
pub use persisted::{CONVERSATION_IR_VERSION, PersistedConversation};
pub use request::ChatRequest;
pub use response::{ChatResponse, ModelId, StopReason};
pub use tool::{ToolCall, ToolName, ToolResult, ToolResultStatus, ToolSpec};
pub use transaction::{ToolCallBatch, ToolResultBatch};
pub use turn::ModelTurn;
pub use usage::{
    CacheCreationDetails, CompletionTokensDetails, PromptTokensDetails, TokenCount, Usage,
};
pub use validator::{ContextValidationError, ContextValidator, SendableContext, StateInvariant};

pub(crate) use part::{AssistantPart, UserPart};
