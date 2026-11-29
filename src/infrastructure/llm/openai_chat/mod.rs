//! OpenAI Chat Completions 防腐层。
//!
//! OpenAI 是唯一需要拆分的路径：domain 中的 ToolResult Item 会拆成独立的
//! `role = "tool"` 消息；共享 ContextCompiler 已经把相邻 assistant 输出和
//! ToolCall Item 归为同一个逻辑轮次。

mod client;
mod decoder;
mod encoder;
mod profile;

pub use client::OpenAiChatModel;
pub use encoder::EncodedRequest;
pub use profile::{OpenAiChatProfile, ReasoningReplayPolicy};

use async_openai::types::chat::CreateChatCompletionResponse;

use crate::domain::llm::{LlmError, ModelRequest, ModelResponse};
use crate::infrastructure::llm::compiler::ContextCompiler;

/// OpenAI Chat 双向编解码器。
///
/// 与网络客户端分离，便于用 golden fixtures 测试协议转换。
#[derive(Debug, Clone, Default)]
pub struct OpenAiChatCodec {
    profile: OpenAiChatProfile,
}

impl OpenAiChatCodec {
    /// 使用默认 Provider Profile 创建编解码器。
    pub fn new() -> Self {
        Self::default()
    }

    /// 使用指定 Provider Profile 创建编解码器。
    pub fn with_profile(profile: OpenAiChatProfile) -> Self {
        Self { profile }
    }

    /// 返回当前 Provider Profile。
    pub fn profile(&self) -> &OpenAiChatProfile {
        &self.profile
    }

    /// 把 domain 请求编译并编码为 OpenAI Chat wire request。
    pub fn encode_request(
        &self,
        model: &str,
        request: &ModelRequest,
    ) -> Result<EncodedRequest, LlmError> {
        let compiled = ContextCompiler::new().compile(request)?;
        encoder::encode_request(model, &self.profile, compiled)
    }

    /// 把 OpenAI Chat wire response 解码为 domain 响应。
    pub fn decode_response(
        &self,
        response: CreateChatCompletionResponse,
    ) -> Result<ModelResponse, LlmError> {
        decoder::decode_response(&self.profile, response)
    }
}
