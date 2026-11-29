//! LLM 防腐层：共享上下文编译、协议编解码和 Provider 适配器。
//!
//! - [`compiler`]：把 Canonical Context 编译为逻辑轮次和工具事务；
//! - [`validator`]：校验工具配对和未完成事务；
//! - [`conversion`]：记录有损转换；
//! - [`OpenAiChatModel`] / [`OpenAiChatCodec`]：OpenAI Chat 协议实现。

pub mod compiler;
pub mod conversion;
pub mod validator;

mod openai_chat;

pub use openai_chat::{
    EncodedRequest, OpenAiChatCodec, OpenAiChatModel, OpenAiChatProfile, ReasoningReplayPolicy,
};
