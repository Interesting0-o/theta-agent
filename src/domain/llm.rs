//! Agent 侧 LLM 端口。
//!
//! 端口直接使用 genai 的中立 chat 类型，不定义第二套会话模型；具体实现位于
//! infrastructure 层。这样依赖方向仍然是 nodes/infrastructure -> domain。

use async_trait::async_trait;
use genai::chat::{ChatRequest, ChatResponse};

/// 薄模型端口：只用于配置隔离和测试替换，不转换协议。
#[async_trait]
pub trait ChatModel: Send + Sync + 'static {
    /// 执行一次非流式补全。
    async fn complete(&self, request: ChatRequest) -> genai::Result<ChatResponse>;
}
